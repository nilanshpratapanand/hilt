use crate::downloads::DownloadFile;
use serde::{Deserialize, Serialize};
use std::{
    io::Read,
    thread,
    time::{Duration, Instant},
};

#[derive(Clone, Serialize, Deserialize)]
pub struct Package {
    pub source: String,
    pub files: Vec<DownloadFile>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Measurement {
    pub package: usize,
    pub source: String,
    pub speed: Option<u64>,
    pub mirror: usize,
}

pub fn sample(url: &str, referer: Option<&str>) -> Option<u64> {
    if !url.starts_with("http") {
        return None;
    }
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(6)))
        .build()
        .into();
    let mut request = agent
        .get(url)
        .header("Range", "bytes=0-1048575")
        .header("Accept-Encoding", "identity");
    if let Some(r) = referer {
        request = request.header("Referer", r);
    }
    let start = Instant::now();
    let mut response = request.call().ok()?;
    let ty = response
        .headers()
        .get("Content-Type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if response.status().as_u16() != 200 && response.status().as_u16() != 206
        || ty.contains("html")
        || ty.contains("json")
    {
        return None;
    }
    let mut stream = response.body_mut().as_reader().take(1024 * 1024);
    let mut buffer = [0u8; 32 * 1024];
    let mut bytes = 0;
    while start.elapsed() < Duration::from_secs(4) {
        match stream.read(&mut buffer) {
            Ok(0) | Err(_) => break,
            Ok(n) => bytes += n,
        }
    }
    (bytes > 0).then(|| (bytes as f64 / start.elapsed().as_secs_f64().max(0.001)) as u64)
}

/// Sample an actual payload. Torrent metadata measures a tracker/file host, not swarm speed.
pub fn rank(packages: &[Package]) -> Vec<Measurement> {
    let mut scores: Vec<_> = packages
        .iter()
        .enumerate()
        .map(|(i, p)| Measurement {
            package: i,
            source: p.source.clone(),
            speed: None,
            mirror: 0,
        })
        .collect();
    let mut links = Vec::new();
    for (i, p) in packages.iter().enumerate() {
        if let Some(f) = p
            .files
            .iter()
            .find(|f| !f.name.to_ascii_lowercase().ends_with(".torrent"))
        {
            for (m, url) in f.urls.iter().enumerate() {
                if url.starts_with("http") {
                    links.push((i, m, url, f.referer.as_deref()));
                }
            }
        }
    }
    if links.len() > 1 || packages.len() > 1 {
        for batch in links.chunks(4) {
            thread::scope(|scope| {
                let workers: Vec<_> = batch
                    .iter()
                    .map(|&(i, m, url, r)| (i, m, scope.spawn(move || sample(url, r))))
                    .collect();
                for (i, m, worker) in workers {
                    let speed = worker.join().unwrap_or_default();
                    if speed > scores[i].speed {
                        scores[i].speed = speed;
                        scores[i].mirror = m;
                    }
                }
            });
        }
    }
    scores.sort_by_key(|s| std::cmp::Reverse(s.speed));
    scores
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
    };
    #[test]
    fn ranks_payload_throughput_and_discards_html() {
        let mut packages = Vec::new();
        let mut servers = Vec::new();
        for (source, delay, ty) in [
            ("slow", 180, "application/zip"),
            ("fast", 2, "application/zip"),
            ("landing page", 0, "text/html"),
        ] {
            let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
            let url = format!("http://{}/game.zip", listener.local_addr().unwrap());
            packages.push(Package {
                source: source.into(),
                files: vec![DownloadFile {
                    name: "game.zip".into(),
                    urls: vec![url],
                    referer: None,
                }],
            });
            servers.push(thread::spawn(move || {
                let (mut s,_)=listener.accept().unwrap();
                let mut r=BufReader::new(&s);
                loop {let mut line=String::new();r.read_line(&mut line).unwrap();if line.trim().is_empty(){break;}}
                thread::sleep(Duration::from_millis(delay));
                write!(s,"HTTP/1.1 200 OK\r\nContent-Length: 65536\r\nContent-Type: {ty}\r\nConnection: close\r\n\r\n").unwrap();
                let _=s.write_all(&[1;65536]);
            }));
        }
        let results = rank(&packages);
        for server in servers {
            server.join().unwrap();
        }
        assert_eq!(results[0].source, "fast");
        assert!(results[0].speed > results[1].speed);
        assert_eq!(results[2].speed, None);
    }
}
