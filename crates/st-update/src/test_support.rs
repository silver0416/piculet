use std::fs;
use std::io::{self, BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
#[cfg(test)]
use std::sync::mpsc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

pub struct TempDir(PathBuf);

impl TempDir {
    pub fn new() -> Self {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::temp_dir();
        loop {
            let index = COUNT.fetch_add(1, Ordering::Relaxed);
            let path = root.join(format!("piculet-update-test-{}-{index}", std::process::id()));
            match fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => panic!("could not create a test directory: {error}"),
            }
        }
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub struct Response {
    status: u16,
    body: Vec<u8>,
    pause: Duration,
    #[cfg(test)]
    stall: Option<(mpsc::Sender<()>, mpsc::Receiver<()>)>,
}

impl Response {
    pub fn new(status: u16, body: impl Into<Vec<u8>>) -> Self {
        Self {
            status,
            body: body.into(),
            pause: Duration::ZERO,
            #[cfg(test)]
            stall: None,
        }
    }

    #[cfg(test)]
    pub fn slow(mut self) -> Self {
        self.pause = Duration::from_millis(35);
        self
    }

    #[cfg(test)]
    pub fn stall(mut self, ready: mpsc::Sender<()>, resume: mpsc::Receiver<()>) -> Self {
        self.stall = Some((ready, resume));
        self
    }

    fn write(self, mut stream: impl Write) -> io::Result<()> {
        write!(
            stream,
            "HTTP/1.1 {} Test\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            self.status,
            self.body.len()
        )?;
        #[cfg(test)]
        let mut stall = self.stall;
        for chunk in self.body.chunks(64 * 1024) {
            stream.write_all(chunk)?;
            #[cfg(test)]
            if let Some((ready, resume)) = stall.take() {
                let _ = ready.send(());
                let _ = resume.recv_timeout(Duration::from_secs(5));
            }
            if !self.pause.is_zero() {
                thread::sleep(self.pause);
            }
        }
        Ok(())
    }
}

pub struct Server {
    pub url: String,
    worker: JoinHandle<Vec<String>>,
}

impl Server {
    pub fn new(responses: impl FnOnce(&str) -> Vec<Response>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock update server");
        listener.set_nonblocking(true).unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let responses = responses(&url);
        let worker = thread::spawn(move || {
            let mut requests = Vec::new();
            for response in responses {
                let deadline = Instant::now() + Duration::from_secs(15);
                let mut stream = loop {
                    match listener.accept() {
                        Ok((stream, _)) => break stream,
                        Err(error)
                            if error.kind() == io::ErrorKind::WouldBlock
                                && Instant::now() < deadline =>
                        {
                            thread::sleep(Duration::from_millis(5));
                        }
                        Err(error) => panic!("did not receive expected mock HTTP request: {error}"),
                    }
                };
                stream.set_nonblocking(false).unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(2)))
                    .unwrap();
                let mut input = BufReader::new(&stream);
                let mut request = String::new();
                loop {
                    let mut line = String::new();
                    if input.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                        break;
                    }
                    request.push_str(&line);
                }
                requests.push(request);
                let _ = response.write(&mut stream);
            }
            requests
        });
        Self { url, worker }
    }

    pub fn requests(self) -> Vec<String> {
        self.worker.join().expect("mock HTTP server")
    }
}
