//! HTTP client for a Cumulus MX instance (the admin interface port, 8998 by
//! default). Calls block, so run them off the UI thread.
//!
//! Endpoints used:
//! * `/api/data/currentdata` for live conditions.
//! * `/api/data/dayfile?draw=1&start=N&length=M` for the full daily history.
//! * `/api/graphdata/*.json` (best effort) to backfill the last day or so of
//!   detailed readings when Isobar first connects.

use std::time::Duration;

use serde_json::Value;

use crate::dayfile::{self, DayRecord};
use crate::error::{CoreError, Result};
use crate::live::LiveReading;
use crate::logfile::{self, LogRecord};

const PAGE: usize = 1000;

#[derive(Clone)]
pub struct MxClient {
    http: reqwest::blocking::Client,
    base: String,
    auth: Option<(String, String)>,
}

/// Normalise what a person types into a base URL: add a scheme, drop a
/// trailing slash, and strip a pasted path such as `/now.html`.
pub fn normalise_base(input: &str) -> String {
    let mut s = input.trim().to_string();
    if !s.contains("://") {
        s = format!("http://{s}");
    }
    if let Some(scheme_end) = s.find("://") {
        let rest = &s[scheme_end + 3..];
        if let Some(slash) = rest.find('/') {
            s.truncate(scheme_end + 3 + slash);
        }
    }
    s.trim_end_matches('/').to_string()
}

impl MxClient {
    pub fn new(base: &str, username: Option<String>, password: Option<String>) -> Result<Self> {
        let http = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(10))
            .connect_timeout(Duration::from_secs(5))
            .user_agent(concat!("Isobar/", env!("CARGO_PKG_VERSION")))
            .build()?;
        let auth = match username {
            Some(u) if !u.trim().is_empty() => Some((u, password.unwrap_or_default())),
            _ => None,
        };
        Ok(MxClient {
            http,
            base: normalise_base(base),
            auth,
        })
    }

    pub fn base(&self) -> &str {
        &self.base
    }

    fn get_json(&self, path: &str) -> Result<Value> {
        let url = format!("{}{}", self.base, path);
        let mut req = self.http.get(&url);
        if let Some((u, p)) = &self.auth {
            req = req.basic_auth(u, Some(p));
        }
        let resp = req.send()?;
        let status = resp.status();
        if !status.is_success() {
            return Err(CoreError::Status(status.as_u16(), path.to_string()));
        }
        let body = resp.text()?;
        serde_json::from_str(&body)
            .map_err(|e| CoreError::Parse(format!("{path} did not return JSON ({e})")))
    }

    /// Current conditions.
    /// Like `get_json`, but an empty body (MX's answer for a log file it
    /// doesn't have) is `None`.
    fn get_json_or_empty(&self, path: &str) -> Result<Option<Value>> {
        let url = format!("{}{}", self.base, path);
        let mut req = self.http.get(&url).timeout(Duration::from_secs(60));
        if let Some((u, p)) = &self.auth {
            req = req.basic_auth(u, Some(p));
        }
        let resp = req.send()?;
        let status = resp.status();
        if !status.is_success() {
            return Err(CoreError::Status(status.as_u16(), path.to_string()));
        }
        let body = resp.text()?;
        if body.trim().is_empty() {
            return Ok(None);
        }
        serde_json::from_str(&body)
            .map(Some)
            .map_err(|e| CoreError::Parse(format!("{path} did not return JSON ({e})")))
    }

    /// The log lines for the meteorological days `from` to `to` inclusive,
    /// a page at a time. An empty list means MX has no log for that time.
    pub fn logfile(
        &self,
        from: chrono::NaiveDate,
        to: chrono::NaiveDate,
    ) -> Result<Vec<LogRecord>> {
        const LOG_PAGE: usize = 2000;
        let mut out = Vec::new();
        let mut start = 0;
        loop {
            let path = format!(
                "/api/data/logfile?from={}&to={}&draw=1&start={start}&length={LOG_PAGE}",
                from.format("%Y-%m-%d"),
                to.format("%Y-%m-%d")
            );
            let Some(v) = self.get_json_or_empty(&path)? else {
                break;
            };
            let total = v.get("recordsTotal").and_then(Value::as_u64).unwrap_or(0) as usize;
            let rows = v
                .get("data")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            if rows.is_empty() {
                break;
            }
            start += rows.len();
            out.extend(rows.iter().filter_map(logfile::from_api_row));
            if start >= total {
                break;
            }
        }
        Ok(out)
    }

    pub fn current(&self) -> Result<LiveReading> {
        let v = self.get_json("/api/data/currentdata")?;
        let now = chrono::Utc::now().timestamp_millis();
        let r = LiveReading::from_json(&v, now);
        if r.looks_valid() {
            Ok(r)
        } else {
            Err(CoreError::Parse(
                "currentdata had no temperature or pressure".into(),
            ))
        }
    }

    fn dayfile_page(&self, start: usize, length: usize) -> Result<(usize, Vec<Value>)> {
        let v = self.get_json(&format!(
            "/api/data/dayfile?draw=1&start={start}&length={length}"
        ))?;
        let total = v
            .get("recordsTotal")
            .and_then(Value::as_u64)
            .ok_or_else(|| CoreError::Parse("dayfile response had no recordsTotal".into()))?
            as usize;
        let rows = v
            .get("data")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        Ok((total, rows))
    }

    /// Number of lines in the station's dayfile.
    pub fn dayfile_total(&self) -> Result<usize> {
        Ok(self.dayfile_page(0, 1)?.0)
    }

    /// Every daily record. `progress(done, total)` is called after each page.
    pub fn dayfile_all<F: FnMut(usize, usize)>(&self, mut progress: F) -> Result<Vec<DayRecord>> {
        let mut out = Vec::new();
        let mut start = 0;
        loop {
            let (total, rows) = self.dayfile_page(start, PAGE)?;
            if rows.is_empty() {
                break;
            }
            start += rows.len();
            out.extend(rows.iter().filter_map(dayfile::from_api_row));
            progress(start.min(total), total);
            if start >= total {
                break;
            }
        }
        Ok(out)
    }

    /// Best-effort backfill of recent detailed readings from the graph-data
    /// endpoints (MX keeps up to a few days, a reading a minute). Files that
    /// are missing or disabled are skipped and listed in the report.
    pub fn recent_series(&self) -> Backfill {
        const FILES: [&str; 7] = [
            "tempdata",
            "pressdata",
            "winddata",
            "wdirdata",
            "raindata",
            "humdata",
            "solardata",
        ];
        let mut out = Backfill::default();
        for file in FILES {
            match self.get_json(&format!("/api/graphdata/{file}.json")) {
                Ok(v) => out.series.extend(parse_graph_series(&v)),
                Err(e) => out.failed.push((file.to_string(), e.to_string())),
            }
        }
        out
    }
}

/// What a graph-data backfill brought back.
#[derive(Debug, Clone, Default)]
pub struct Backfill {
    /// `(metric, points)` with Unix-ms timestamps.
    pub series: Vec<(String, Vec<(i64, f64)>)>,
    /// Files that couldn't be read, with the reason.
    pub failed: Vec<(String, String)>,
}

impl Backfill {
    pub fn points(&self) -> usize {
        self.series.iter().map(|s| s.1.len()).sum()
    }
}

/// The series in one graph-data file: `{"temp": [[ms, value], ...], ...}`.
/// Series Isobar doesn't keep are skipped.
pub fn parse_graph_series(v: &Value) -> Vec<(String, Vec<(i64, f64)>)> {
    let Some(obj) = v.as_object() else {
        return Vec::new();
    };
    obj.iter()
        .filter_map(|(key, series)| {
            let metric = metric_for_graph_key(key)?;
            let pts: Vec<(i64, f64)> = series
                .as_array()?
                .iter()
                .filter_map(|p| {
                    let p = p.as_array()?;
                    Some((p.first()?.as_f64()? as i64, p.get(1)?.as_f64()?))
                })
                .collect();
            (!pts.is_empty()).then(|| (metric.to_string(), pts))
        })
        .collect()
}

/// Map MX graph-data series names onto Isobar's sample metric names.
pub fn metric_for_graph_key(key: &str) -> Option<&'static str> {
    Some(match key.to_ascii_lowercase().as_str() {
        "temp" => "temp",
        "dew" => "dew",
        "feelslike" => "feels",
        "hum" => "hum",
        "press" => "press",
        "wspeed" => "wind",
        "wgust" => "gust",
        "bearing" => "bearing",
        "rfall" => "rain_today",
        "rrate" => "rain_rate",
        "solarrad" => "solar",
        "uv" => "uv",
        "intemp" => "intemp",
        "inhum" => "inhum",
        _ => return None,
    })
}

/// A Cumulus MX interface found on the local network.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    /// The base address to use, "http://192.168.1.20:8998".
    pub url: String,
    pub version: Option<String>,
    /// The temperature it reported, with its unit, to tell stations apart.
    pub reading: Option<String>,
}

/// The usual port of the MX interface.
pub const MX_PORT: u16 = 8998;

/// This computer's address on the local network: the one it would send
/// from to reach the internet. Nothing is sent to find it.
pub fn local_address() -> Option<std::net::Ipv4Addr> {
    let sock = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    sock.connect("192.0.2.1:9").ok()?;
    match sock.local_addr().ok()?.ip() {
        std::net::IpAddr::V4(ip) if !ip.is_loopback() && !ip.is_unspecified() => Some(ip),
        _ => None,
    }
}

/// The addresses to try: this computer, then the 254 others on its
/// network (the last number changed).
pub fn neighbours(me: Option<std::net::Ipv4Addr>) -> Vec<std::net::Ipv4Addr> {
    let mut out = vec![std::net::Ipv4Addr::LOCALHOST];
    if let Some(me) = me {
        let [a, b, c, _] = me.octets();
        out.extend((1..=254).map(|d| std::net::Ipv4Addr::new(a, b, c, d)));
    }
    out
}

/// Look for Cumulus MX on `port` at each of `addrs`: a quick knock on the
/// port, then a request for its current data to be sure it's MX. Takes a
/// few seconds; run it off the UI thread.
pub fn find_stations(addrs: &[std::net::Ipv4Addr], port: u16) -> Vec<Found> {
    use std::net::{SocketAddr, TcpStream};
    let open: std::sync::Mutex<Vec<std::net::Ipv4Addr>> = Default::default();
    std::thread::scope(|scope| {
        for chunk in addrs.chunks(addrs.len().div_ceil(48).max(1)) {
            let open = &open;
            scope.spawn(move || {
                for ip in chunk {
                    let at = SocketAddr::from((*ip, port));
                    if TcpStream::connect_timeout(&at, Duration::from_millis(400)).is_ok() {
                        open.lock().unwrap().push(*ip);
                    }
                }
            });
        }
    });
    let mut open = open.into_inner().unwrap_or_default();
    open.sort();
    open.dedup();
    let mut found: Vec<Found> = Vec::new();
    for ip in open {
        let url = format!("http://{ip}:{port}");
        let Ok(c) = MxClient::new(&url, None, None) else {
            continue;
        };
        match c.current() {
            Ok(r) => found.push(Found {
                url,
                version: r.mx_version.clone(),
                reading: r.temp.map(|t| format!("{t:.1}{}", r.units.temp)),
            }),
            // A secured interface still answers, asking for a login.
            Err(CoreError::Status(401, _)) => found.push(Found {
                url,
                version: None,
                reading: None,
            }),
            Err(_) => {}
        }
    }
    // The same station seen on this computer and on the network: keep the
    // network address, which other computers can use too.
    if found.len() > 1 {
        found.retain(|f| !f.url.contains("127.0.0.1"));
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalises_urls() {
        assert_eq!(
            normalise_base("192.168.1.20:8998"),
            "http://192.168.1.20:8998"
        );
        assert_eq!(
            normalise_base("http://pi.local:8998/"),
            "http://pi.local:8998"
        );
        assert_eq!(
            normalise_base(" http://pi:8998/now.html "),
            "http://pi:8998"
        );
        assert_eq!(
            normalise_base("https://wx.example.com"),
            "https://wx.example.com"
        );
    }

    /// The start of a real `tempdata.json` from the owner's MX 5.1.5: one
    /// reading a minute, Unix-ms timestamps in UTC, 72 hours deep.
    #[test]
    fn parses_real_graph_data() {
        let v: Value = serde_json::from_str(include_str!(
            "../tests/fixtures/graphdata-tempdata-mx-5.1.5.json"
        ))
        .unwrap();
        let s = parse_graph_series(&v);
        let (metric, pts) = s.iter().find(|s| s.0 == "intemp").unwrap();
        assert_eq!(metric, "intemp");
        assert_eq!(pts.len(), 8);
        assert_eq!(pts[0], (1_792_047_420_000, 21.2));
        assert_eq!(pts[1].0 - pts[0].0, 60_000);
        assert_eq!(pts[7], (1_792_047_840_000, 21.2));
    }

    #[test]
    fn graph_keys() {
        assert_eq!(metric_for_graph_key("SolarRad"), Some("solar"));
        assert_eq!(metric_for_graph_key("intemp"), Some("intemp"));
        assert_eq!(metric_for_graph_key("heatindex"), None);
    }

    #[test]
    fn unreachable_station_is_a_clean_error() {
        let c = MxClient::new("http://127.0.0.1:9", None, None).unwrap();
        let err = c.current().unwrap_err();
        assert!(matches!(err, CoreError::Http(_)), "{err:?}");
    }

    #[test]
    fn finds_a_station() {
        use std::io::{Read, Write};
        // A stand-in MX on this computer, at a port of its own.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let body = include_str!("../tests/fixtures/currentdata-mx-5.1.5.json");
        std::thread::spawn(move || {
            for stream in listener.incoming().take(4) {
                let Ok(mut s) = stream else { continue };
                let mut buf = [0u8; 2048];
                let n = s.read(&mut buf).unwrap_or(0);
                if n == 0 {
                    continue; // the knock on the port
                }
                let _ = write!(
                    s,
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        let found = find_stations(&neighbours(None), port);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].url, format!("http://127.0.0.1:{port}"));
        assert_eq!(found[0].version.as_deref(), Some("5.1.5"));
        // Nothing listening: nothing found.
        let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let none = free.local_addr().unwrap().port();
        drop(free);
        assert!(find_stations(&neighbours(None), none).is_empty());
        let n = neighbours(Some(std::net::Ipv4Addr::new(192, 168, 1, 37)));
        assert_eq!(n.len(), 255);
        assert_eq!(n[1], std::net::Ipv4Addr::new(192, 168, 1, 1));
    }
}
