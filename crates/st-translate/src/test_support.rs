//! 本機假 HTTP 伺服器，用於不連外網的完整單元測試。

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// 伺服器記錄到的單筆 HTTP 請求。
#[derive(Clone, Debug)]
pub(crate) struct RecordedRequest {
    pub(crate) method: String,
    pub(crate) target: String,
    pub(crate) headers: String,
    pub(crate) body: Vec<u8>,
}

impl RecordedRequest {
    pub(crate) fn body_str(&self) -> &str {
        std::str::from_utf8(&self.body).unwrap_or("")
    }
}

pub(crate) struct Response {
    status: u16,
    content_type: &'static str,
    body: Vec<u8>,
    pause: Duration,
    stall: Option<(mpsc::Sender<()>, mpsc::Receiver<()>)>,
    stall_before_headers: bool,
}

impl Response {
    pub(crate) fn json(status: u16, body: impl Into<Vec<u8>>) -> Self {
        Self {
            status,
            content_type: "application/json; charset=UTF-8",
            body: body.into(),
            pause: Duration::ZERO,
            stall: None,
            stall_before_headers: false,
        }
    }

    pub(crate) fn html(status: u16, body: impl Into<Vec<u8>>) -> Self {
        Self {
            status,
            content_type: "text/html; charset=UTF-8",
            body: body.into(),
            pause: Duration::ZERO,
            stall: None,
            stall_before_headers: false,
        }
    }

    /// 送出標頭前延遲指定時間，模擬緩慢或逾時的端點。
    pub(crate) fn delay(mut self, delay: Duration) -> Self {
        self.pause = delay;
        self.stall_before_headers = true;
        self
    }

    /// 收到請求後在回傳標頭前卡住，模擬端點連線後無回應（測試取消或逾時）。
    pub(crate) fn stall_before_headers(
        mut self,
        ready: mpsc::Sender<()>,
        resume: mpsc::Receiver<()>,
    ) -> Self {
        self.stall = Some((ready, resume));
        self.stall_before_headers = true;
        self
    }

    /// 先送出標頭與第一塊資料再卡住，模擬讀取回應途中被取消。
    pub(crate) fn stall_during_body(
        mut self,
        ready: mpsc::Sender<()>,
        resume: mpsc::Receiver<()>,
    ) -> Self {
        self.stall = Some((ready, resume));
        self.stall_before_headers = false;
        self
    }

    fn write(mut self, mut stream: impl Write) -> io::Result<()> {
        if self.stall_before_headers {
            if !self.pause.is_zero() {
                thread::sleep(self.pause);
            }
            if let Some((ready, resume)) = self.stall.take() {
                let _ = ready.send(());
                let _ = resume.recv_timeout(Duration::from_secs(5));
            }
        }
        write!(
            stream,
            "HTTP/1.1 {} Test\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            self.status,
            self.content_type,
            self.body.len()
        )?;
        stream.flush()?;

        if self.body.is_empty() {
            return Ok(());
        }

        let mut stall = self.stall.take();
        for chunk in self.body.chunks(16 * 1024) {
            stream.write_all(chunk)?;
            stream.flush()?;
            if let Some((ready, resume)) = stall.take() {
                let _ = ready.send(());
                let _ = resume.recv_timeout(Duration::from_secs(5));
            }
            if !self.stall_before_headers && !self.pause.is_zero() {
                thread::sleep(self.pause);
            }
        }
        Ok(())
    }
}

pub(crate) struct Server {
    pub(crate) url: String,
    stop: Arc<AtomicBool>,
    recorded: Arc<Mutex<Vec<RecordedRequest>>>,
    worker: Option<JoinHandle<()>>,
}

impl Server {
    /// 以自訂路由函式回應每筆請求，方便測試多端點降級、冷卻與重試。
    pub(crate) fn routed(
        handler: impl Fn(&RecordedRequest) -> Response + Send + Sync + 'static,
    ) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock translate server");
        listener.set_nonblocking(true).unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let stop = Arc::new(AtomicBool::new(false));
        let worker_stop = Arc::clone(&stop);
        let recorded = Arc::new(Mutex::new(Vec::new()));
        let worker_recorded = Arc::clone(&recorded);
        let handler = Arc::new(handler);

        let worker = thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(30);
            while !worker_stop.load(Ordering::Relaxed) && Instant::now() < deadline {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let handler = Arc::clone(&handler);
                        let recorded = Arc::clone(&worker_recorded);
                        // 每條連線獨立處理，逾時測試的慢連線才不會阻塞同伺服器的備援請求。
                        thread::spawn(move || {
                            let _ = stream.set_nonblocking(false);
                            let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
                            let _ = stream.set_write_timeout(Some(Duration::from_secs(3)));
                            if let Ok(req) = read_request(&mut stream) {
                                recorded.lock().unwrap().push(req.clone());
                                let response = handler(&req);
                                let _ = response.write(&mut stream);
                            }
                        });
                    }
                    Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });

        Self {
            url,
            stop,
            recorded,
            worker: Some(worker),
        }
    }

    pub(crate) fn requests(&self) -> Vec<RecordedRequest> {
        self.recorded.lock().unwrap().clone()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

fn read_request(stream: &mut std::net::TcpStream) -> io::Result<RecordedRequest> {
    let mut reader = BufReader::new(stream);
    let mut request_line = String::new();
    if reader.read_line(&mut request_line)? == 0 {
        return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "empty request"));
    }
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let target = parts.next().unwrap_or("").to_string();

    let mut headers = String::new();
    let mut content_length = 0usize;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 || line == "\r\n" {
            break;
        }
        if let Some((name, value)) = line.split_once(':')
            && name.trim().eq_ignore_ascii_case("content-length")
        {
            content_length = value.trim().parse().unwrap_or(0);
        }
        headers.push_str(&line);
    }

    let mut body = vec![0u8; content_length];
    if content_length > 0 {
        reader.read_exact(&mut body)?;
    }

    Ok(RecordedRequest {
        method,
        target,
        headers,
        body,
    })
}
