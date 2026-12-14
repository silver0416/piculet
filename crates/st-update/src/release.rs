use std::io::Read;
use std::time::Duration;

use serde_json::Value;
use ureq::http::StatusCode;

use crate::{ASSET_NAME, RELEASES_URL, UpdateAsset, UpdateError, UpdateInfo};

const GITHUB_API: &str = "https://api.github.com/repos/silver0416/piculet";
const MAX_RESPONSE: u64 = 512 * 1024;
const ASSET_SIZE: std::ops::RangeInclusive<u64> = (1024 * 1024)..=(300 * 1024 * 1024);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const RESPONSE_TIMEOUT: Duration = Duration::from_secs(60);
// Applies to each read. A total body timeout would make the download fail on slow connections.
const STALL_TIMEOUT: Duration = Duration::from_secs(30);
const USER_AGENT: &str = concat!("Piculet/", env!("CARGO_PKG_VERSION"));

#[cfg(debug_assertions)]
pub(crate) fn debug_api() -> Option<String> {
    std::env::var("PICULET_UPDATE_API")
        .ok()
        .filter(|url| !url.trim().is_empty())
}

#[cfg(not(debug_assertions))]
pub(crate) fn debug_api() -> Option<String> {
    None
}

#[derive(Clone)]
pub(crate) struct Api {
    base: String,
    asset_prefix: String,
    agent: ureq::Agent,
}

impl Api {
    pub(crate) fn configured() -> Self {
        Self::new(debug_api().as_deref())
    }

    pub(crate) fn new(test_base: Option<&str>) -> Self {
        let base = test_base.unwrap_or(GITHUB_API).trim_end_matches('/');
        let config = ureq::Agent::config_builder()
            .https_only(test_base.is_none())
            .http_status_as_error(false)
            .timeout_connect(Some(CONNECT_TIMEOUT))
            .timeout_recv_response(Some(RESPONSE_TIMEOUT))
            .timeout_per_read(Some(STALL_TIMEOUT))
            .user_agent(USER_AGENT);
        // Local test traffic must stay local even on machines configured with a proxy.
        let config = if test_base.is_some() {
            config.proxy(None)
        } else {
            config
        };
        Self {
            base: base.into(),
            asset_prefix: test_base.map_or_else(
                || format!("{RELEASES_URL}/download/"),
                |_| format!("{base}/"),
            ),
            agent: config.build().into(),
        }
    }

    pub(crate) fn check(&self, current: &str) -> Result<Option<UpdateInfo>, UpdateError> {
        let response = self
            .agent
            .get(&format!("{}/releases/latest", self.base))
            .config()
            .timeout_recv_body(Some(RESPONSE_TIMEOUT))
            .build()
            .header("Accept", "application/vnd.github+json")
            .call()
            .map_err(network)?;
        let mut body = successful(response, true)?;
        let mut bytes = Vec::new();
        body.as_reader()
            .take(MAX_RESPONSE + 1)
            .read_to_end(&mut bytes)
            .map_err(network)?;
        if bytes.len() as u64 > MAX_RESPONSE {
            return Err(UpdateError::BadResponse(
                "Release metadata exceeds 512 KiB".into(),
            ));
        }
        let raw: Value = serde_json::from_slice(&bytes)
            .map_err(|error| UpdateError::BadResponse(error.to_string()))?;
        self.parse(&raw, current)
    }

    fn parse(&self, raw: &Value, current: &str) -> Result<Option<UpdateInfo>, UpdateError> {
        if raw["draft"] == true || raw["prerelease"] == true {
            return Ok(None);
        }
        let version = raw["tag_name"]
            .as_str()
            .map(strip_v)
            .and_then(|tag| version_parts(tag).map(|parts| (tag, parts)))
            .ok_or_else(|| UpdateError::BadResponse("Invalid release version".into()))?;
        let current = version_parts(strip_v(current))
            .ok_or_else(|| UpdateError::BadResponse("Invalid current version".into()))?;
        if version.1 <= current {
            return Ok(None);
        }
        let page_prefix = format!("{RELEASES_URL}/");
        let page_url = raw["html_url"]
            .as_str()
            .filter(|url| url.starts_with(&page_prefix))
            .unwrap_or(RELEASES_URL)
            .into();
        let asset = raw["assets"]
            .as_array()
            .and_then(|assets| assets.iter().find_map(|asset| self.parse_asset(asset)));
        Ok(Some(UpdateInfo {
            version: version.0.into(),
            page_url,
            asset,
        }))
    }

    fn parse_asset(&self, raw: &Value) -> Option<UpdateAsset> {
        if raw["name"] != ASSET_NAME || raw["state"] != "uploaded" {
            return None;
        }
        let sha256 = raw["digest"].as_str()?.strip_prefix("sha256:")?;
        let asset = UpdateAsset {
            url: raw["browser_download_url"].as_str()?.into(),
            size: raw["size"].as_u64()?,
            sha256: sha256.to_ascii_lowercase(),
        };
        self.valid_asset(&asset).then_some(asset)
    }

    pub(crate) fn valid_asset(&self, asset: &UpdateAsset) -> bool {
        asset.url.starts_with(&self.asset_prefix)
            && ASSET_SIZE.contains(&asset.size)
            && is_digest(&asset.sha256)
    }

    pub(crate) fn asset_body(&self, url: &str) -> Result<ureq::Body, UpdateError> {
        let response = self.agent.get(url).call().map_err(network)?;
        successful(response, false)
    }
}

fn successful(
    response: ureq::http::Response<ureq::Body>,
    checking: bool,
) -> Result<ureq::Body, UpdateError> {
    match response.status() {
        StatusCode::NOT_FOUND if checking => Err(UpdateError::NoRelease),
        StatusCode::FORBIDDEN | StatusCode::TOO_MANY_REQUESTS => Err(UpdateError::RateLimited),
        status if status.is_success() => Ok(response.into_body()),
        status => Err(UpdateError::BadResponse(format!(
            "HTTP {}",
            status.as_u16()
        ))),
    }
}

fn strip_v(version: &str) -> &str {
    version.strip_prefix('v').unwrap_or(version)
}

pub(crate) fn version_parts(version: &str) -> Option<[u32; 4]> {
    let mut parts = [0; 4];
    for (index, part) in version.split('.').enumerate() {
        if part.is_empty() || !part.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        *parts.get_mut(index)? = part.parse().ok()?;
    }
    Some(parts)
}

pub(crate) fn is_digest(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

pub(crate) fn network(error: impl std::fmt::Display) -> UpdateError {
    UpdateError::Network(error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{Response, Server};
    use serde_json::json;

    fn release() -> Value {
        json!({
            "tag_name": "v1.12.2",
            "html_url": format!("{RELEASES_URL}/tag/v1.12.2"),
            "draft": false, "prerelease": false,
            "assets": [{
                "name": ASSET_NAME,
                "browser_download_url": format!("{RELEASES_URL}/download/v1.12.2/{ASSET_NAME}"),
                "state": "uploaded",
                "size": 1024 * 1024,
                "digest": format!("sha256:{}", "aB".repeat(32))
            }]
        })
    }

    #[test]
    fn parses_numeric_versions_and_ignores_zeros_in_missing_parts() {
        let api = Api::new(None);
        let mut raw = release();
        assert!(api.parse(&raw, "1.9.0").unwrap().is_some());
        assert_eq!(api.parse(&raw, "v1.12.2.0"), Ok(None));
        assert_eq!(api.parse(&raw, "1.13"), Ok(None));
        for (tag, parts) in [
            ("1", [1, 0, 0, 0]),
            ("1.00.2.4294967295", [1, 0, 2, u32::MAX]),
        ] {
            assert_eq!(version_parts(tag), Some(parts));
        }
        for tag in [
            "",
            "v",
            "v1.",
            "1..2",
            "1.2.3.4.5",
            "1.2-beta",
            " 1",
            "+1",
            "１",
            "1.4294967296",
        ] {
            raw["tag_name"] = tag.into();
            assert!(matches!(
                api.parse(&raw, "0"),
                Err(UpdateError::BadResponse(_))
            ));
        }
        for field in ["draft", "prerelease"] {
            let mut raw = release();
            raw[field] = true.into();
            assert_eq!(api.parse(&raw, "0"), Ok(None));
        }
    }

    #[test]
    fn rejects_each_invalid_asset_without_discarding_the_release() {
        let api = Api::new(None);
        let raw = release();
        let valid = api.parse(&raw, "0").unwrap().unwrap();
        assert_eq!(valid.version, "1.12.2");
        assert_eq!(valid.page_url, format!("{RELEASES_URL}/tag/v1.12.2"));
        assert_eq!(valid.asset.unwrap().sha256, "ab".repeat(32));

        for (field, value) in [
            ("name", json!("piculet.exe")),
            (
                "browser_download_url",
                json!(format!("{RELEASES_URL}/tag/v1.12.2/{ASSET_NAME}")),
            ),
            (
                "browser_download_url",
                json!("https://example.invalid/download/Piculet.exe"),
            ),
            ("state", json!("new")),
            ("size", json!(1024 * 1024 - 1)),
            ("size", json!(300 * 1024 * 1024 + 1)),
            ("digest", Value::Null),
            ("digest", json!(format!("not-sha256:{}", "a".repeat(64)))),
            ("digest", json!(format!("sha256:{}", "a".repeat(63)))),
            ("digest", json!(format!("sha256:{}", "z".repeat(64)))),
        ] {
            let mut raw = raw.clone();
            raw["assets"][0][field] = value;
            assert_eq!(
                api.parse(&raw, "0").unwrap().unwrap().asset,
                None,
                "{field}"
            );
        }
        let mut raw = raw;
        raw["html_url"] = format!("{RELEASES_URL}-other/tag/v1").into();
        assert_eq!(
            api.parse(&raw, "0").unwrap().unwrap().page_url,
            RELEASES_URL
        );
    }

    #[test]
    fn maps_http_errors_and_sends_the_github_headers() {
        let server = Server::new(|_| {
            [404, 403, 429, 500]
                .map(|status| Response::new(status, Vec::new()))
                .into()
        });
        let api = Api::new(Some(&server.url));
        for expected in [
            UpdateError::NoRelease,
            UpdateError::RateLimited,
            UpdateError::RateLimited,
            UpdateError::BadResponse("HTTP 500".into()),
        ] {
            assert_eq!(api.check("0"), Err(expected));
        }
        for request in server.requests() {
            let request = request.to_ascii_lowercase();
            assert!(request.starts_with("get /releases/latest http/1.1"));
            assert!(request.contains("accept: application/vnd.github+json"));
            assert!(request.contains(&format!("user-agent: {}", USER_AGENT.to_ascii_lowercase())));
        }
    }

    #[test]
    fn caps_release_metadata_at_512_kib() {
        let server = Server::new(|_| {
            let mut edge = serde_json::to_vec(&release()).unwrap();
            edge.resize(MAX_RESPONSE as usize, b' ');
            let mut too_big = edge.clone();
            too_big.push(b' ');
            vec![
                Response::new(200, edge),
                Response::new(200, too_big),
                Response::new(200, b"not JSON"),
            ]
        });
        let api = Api::new(Some(&server.url));
        assert!(api.check("0").unwrap().is_some());
        assert!(matches!(api.check("0"), Err(UpdateError::BadResponse(_))));
        assert!(matches!(api.check("0"), Err(UpdateError::BadResponse(_))));
        server.requests();
    }

    #[test]
    fn debug_api_requires_a_path_boundary_for_assets() {
        let api = Api::new(Some("http://127.0.0.1:1234/mock/"));
        let mut raw = release();
        raw["assets"][0]["browser_download_url"] = "http://127.0.0.1:1234/mock/Piculet.exe".into();
        assert!(api.parse(&raw, "0").unwrap().unwrap().asset.is_some());
        raw["assets"][0]["browser_download_url"] =
            "http://127.0.0.1:1234/mock-escape/Piculet.exe".into();
        assert!(api.parse(&raw, "0").unwrap().unwrap().asset.is_none());
    }

    #[cfg(not(debug_assertions))]
    #[test]
    fn release_build_always_uses_github_over_https() {
        let api = Api::configured();
        assert!(crate::enabled());
        assert_eq!(api.base, GITHUB_API);
        assert!(api.agent.config().https_only());
    }
}
