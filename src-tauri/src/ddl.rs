use super::*;
use std::{
    io::{Read, Seek, SeekFrom, Write},
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
    time::{Duration, Instant},
};

fn disk(e: std::io::Error) -> String {
    if e.kind() == std::io::ErrorKind::StorageFull || matches!(e.raw_os_error(), Some(39 | 112)) {
        format!("DISK_FULL: {e}")
    } else {
        format!("File operation failed: {e}")
    }
}

fn network(e: ureq::Error) -> String {
    let code = match e {
        ureq::Error::StatusCode(401 | 403 | 404 | 410) => "EXPIRED_LINK",
        ureq::Error::StatusCode(429) => "HOSTER_RATE_LIMITED",
        ureq::Error::StatusCode(500..=599) => "HOSTER_UNAVAILABLE",
        _ => "NETWORK",
    };
    format!("{code}: {e}")
}

fn client() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_recv_body(Some(Duration::from_secs(30)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .timeout_connect(Some(Duration::from_secs(15)))
        .user_agent("Hilt/0.1")
        .build()
        .into()
}

struct Remote {
    url: String,
    referer: Option<String>,
    size: u64,
    ranges: bool,
    validator: Option<String>,
}

fn get(
    agent: &ureq::Agent,
    url: &str,
    referer: Option<&str>,
    range: Option<&str>,
    validator: Option<&str>,
) -> Result<ureq::http::Response<ureq::Body>> {
    let mut req = agent.get(url).header("Accept-Encoding", "identity");
    if let Some(r) = referer {
        req = req.header("Referer", r);
    }
    if let Some(r) = range {
        req = req.header("Range", r);
    }
    if let Some(v) = validator {
        req = req.header("If-Range", v);
    }
    let res = req.call().map_err(network)?;
    let ty = header(&res, "content-type")
        .split(';')
        .next()
        .unwrap_or("")
        .trim();
    if ty.eq_ignore_ascii_case("text/html") || ty.eq_ignore_ascii_case("application/xhtml+xml") {
        return Err("EXPIRED_LINK: host returned an HTML page.".into());
    }
    if !matches!(res.status().as_u16(), 200 | 206) {
        return Err(format!(
            "HOSTER_UNAVAILABLE: unexpected HTTP {}.",
            res.status()
        ));
    }
    Ok(res)
}

fn header<'a>(r: &'a ureq::http::Response<ureq::Body>, key: &str) -> &'a str {
    r.headers()
        .get(key)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
}

impl Remote {
    fn inspect(agent: &ureq::Agent, url: String, referer: Option<String>) -> Result<Self> {
        let r = get(agent, &url, referer.as_deref(), Some("bytes=0-0"), None)?;
        let ranges = r.status() == 206;
        let length = if ranges {
            content_range(header(&r, "content-range")).filter(|&(s, _, _)| s == 0).map_or("", |(_, _, total)| total)
        } else {
            header(&r, "content-length")
        };
        let size = length
            .parse()
            .ok()
            .filter(|&n| n > 0)
            .ok_or("HOSTER_UNAVAILABLE: host did not provide a verifiable file size.")?;
        let validator = [header(&r, "etag"), header(&r, "last-modified")]
            .into_iter()
            .find(|v| !v.is_empty() && !v.starts_with("W/"))
            .map(str::to_owned);
        use ureq::ResponseExt;
        let url = r.get_uri().to_string();
        Ok(Self {
            url,
            referer,
            size,
            ranges,
            validator,
        })
    }
}

#[derive(Serialize, Deserialize)]
struct Receipt {
    name: String,
    source: Vec<String>,
    direct: String,
    size: u64,
}

fn receipt(dir: &Path, i: usize) -> PathBuf {
    dir.join(format!(".part-{}.done", i + 1))
}

fn verified(dir: &Path, i: usize, file: &DownloadFile) -> Option<Receipt> {
    let r: Receipt = serde_json::from_slice(&fs::read(receipt(dir, i)).ok()?).ok()?;
    let meta = fs::symlink_metadata(dir.join(&file.name)).ok()?;
    (r.name == file.name
        && r.source == file.urls
        && r.size > 0
        && meta.is_file()
        && meta.len() == r.size)
        .then_some(r)
}

fn gate(dir: &Path, files: &[DownloadFile]) -> Result<()> {
    let bad: Vec<_> = files
        .iter()
        .enumerate()
        .filter(|(i, f)| verified(dir, *i, f).is_none())
        .map(|(i, _)| (i + 1).to_string())
        .collect();
    if bad.is_empty() {
        Ok(())
    } else {
        Err(format!("PARTS_INCOMPLETE: check parts {}.", bad.join(", ")))
    }
}

fn save_json(path: &Path, value: &impl Serialize) -> Result<()> {
    let mut temp = tempfile::NamedTempFile::new_in(path.parent().unwrap()).map_err(disk)?;
    serde_json::to_writer(&mut temp, value).map_err(err)?;
    temp.as_file().sync_all().map_err(disk)?;
    temp.persist(path).map_err(|e| disk(e.error))?;
    Ok(())
}

/// "bytes START-END/TOTAL" -> (START, END, TOTAL text).
fn content_range(v: &str) -> Option<(u64, u64, &str)> {
    let (span, total) = v.trim().strip_prefix("bytes ")?.split_once('/')?;
    let (a, b) = span.split_once('-')?;
    Some((a.trim().parse().ok()?, b.trim().parse().ok()?, total.trim()))
}

/// Does a 206 answer carry exactly the bytes asked for? Some hosts (dl.fuckingfast.co) always
/// report the range as running to the end of the file while sending, and declaring in
/// Content-Length, only the bytes requested. The body length is enforced again while reading.
fn range_matches(content_range_value: &str, content_length: &str, from: u64, to: u64, size: u64) -> bool {
    let Some((a, b, total)) = content_range(content_range_value) else { return false };
    if a != from || total != size.to_string() {
        return false;
    }
    b == to || (b + 1 == size && content_length.trim().parse::<u64>().ok() == Some(to - from + 1))
}

fn write_range(
    agent: &ureq::Agent,
    remote: &Remote,
    path: &Path,
    bounds: Option<(u64, u64)>,
    stop: &AtomicBool,
    done: &AtomicU64,
    received: &AtomicU64,
) -> Result<()> {
    let (start, end) = bounds.unwrap_or((0, remote.size));
    let existing = if bounds.is_some() {
        fs::metadata(path).map(|m| m.len()).unwrap_or(0)
    } else {
        0
    };
    if existing > end - start {
        return Err("RANGE: invalid checkpoint.".into());
    }
    done.fetch_add(existing, Ordering::Relaxed);
    if existing == end - start {
        return Ok(());
    }
    let range = bounds.map(|_| format!("bytes={}-{}", start + existing, end - 1));
    let mut r = get(
        agent,
        &remote.url,
        remote.referer.as_deref(),
        range.as_deref(),
        remote.validator.as_deref(),
    )?;
    if bounds.is_some()
        && (r.status() != 206
            || !range_matches(header(&r, "content-range"), header(&r, "content-length"), start + existing, end - 1, remote.size))
    {
        return Err("RANGE: host stopped honoring byte ranges.".into());
    }
    if bounds.is_none() && r.status() != 200 {
        return Err("NETWORK: incomplete full-file response.".into());
    }
    let mut out = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(bounds.is_none())
        .open(path)
        .map_err(disk)?;
    out.seek(SeekFrom::Start(existing)).map_err(disk)?;
    let mut reader = r.body_mut().as_reader();
    let mut left = end - start - existing;
    let mut buf = [0; 65536];
    loop {
        if stop.load(Ordering::Relaxed) {
            return Err("Paused".into());
        }
        let n = reader.read(&mut buf).map_err(|e| format!("NETWORK: {e}"))?;
        if n == 0 {
            break;
        }
        left = left
            .checked_sub(n as u64)
            .ok_or("EXPIRED_LINK: oversized response.")?;
        out.write_all(&buf[..n]).map_err(disk)?;
        received.fetch_add(n as u64, Ordering::Relaxed);
        done.fetch_add(n as u64, Ordering::Relaxed);
    }
    out.sync_all().map_err(disk)?;
    if left != 0 {
        return Err("NETWORK: transfer ended early.".into());
    }
    Ok(())
}

/// Per-host parallel segment cap.
/// Returns the number of connections to open for `url` and
/// whether a previous failed range attempt has permanently downgraded this host to 1.
fn host_caps(url: &str, single_flag: &Path) -> (usize, bool) {
    let host = Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_ascii_lowercase))
        .unwrap_or_default();
    let cap = if host.ends_with("fuckingfast.co") || host == "fuckingfast.net" {
        2
    } else if host.ends_with("bzzhr.to") || host.ends_with("bzzhr.co") {
        2
    } else if host.ends_with("fileditch.com") || host.ends_with("itsfileditchfiles.st") {
        2
    } else if host == "pixeldrain.com" {
        6
    } else {
        16
    };
    let downed = single_flag.exists();
    (cap, downed)
}

fn transfer(
    agent: &ureq::Agent,
    r: &Remote,
    work: &Path,
    single: bool,
    mut report: impl FnMut(Progress) -> bool,
) -> Result<PathBuf> {
    let checkpoint = work.join("identity");
    let single_flag = work.join("single.flag");
    // Size + validator only. The direct URL is not part of it: hosts like FuckingFast hand out a
    // new signed link every time a page is resolved, and using it here threw away every
    // finished byte on each retry. The work folder already belongs to one part of one job, and
    // the size is checked again after the transfer.
    let identity = serde_json::json!([r.size, r.validator]);
    let same = fs::read(&checkpoint)
        .ok()
        .and_then(|b| serde_json::from_slice::<Vec<serde_json::Value>>(&b).ok())
        .is_some_and(|old| old.len() >= 2 && old[0] == identity[0] && old[1] == identity[1]);
    let (cap, permanently_single) = host_caps(&r.url, &single_flag);
    // The layout (how many segments) depends only on the file and host, so a resume always finds
    // its segments again. Falling back to one connection runs the same segments one at a time.
    let count = if r.ranges && r.size >= 8 * 1024 * 1024 {
        // Keep a partially downloaded file's segment boundaries across upgrades.
        let previous = same.then(|| fs::read_dir(work).ok()?.flatten().find_map(|f| {
            let name=f.file_name();let name=name.to_str()?;
            let (count,index)=name.strip_prefix("chunk-")?.split_once('-')?;
            let n=count.parse::<usize>().ok()?;
            (n>0 && n<=16 && index.parse::<usize>().ok()?<n).then_some(n)
        })).flatten();
        previous.unwrap_or_else(|| {
            if r.size >= 256 * 1024 * 1024 { cap }
            else if r.size >= 64 * 1024 * 1024 { cap.min(8) }
            else { cap.min(4) }
        })
    } else {
        1
    };
    let parallel = !(single || permanently_single);
    let segmented = r.ranges;
    // Where each segment starts in the finished file (the end of the last one is the file size).
    let offset = |i: usize| if i >= count { r.size } else { r.size / count as u64 * i as u64 };
    let merged = work.join("assembled");
    let journal = work.join("merge.json");
    // Joining segments consumes them. The journal records how many are already in `assembled`,
    // so a restart carries on instead of downloading them again.
    let merged_upto = if same {
        fs::read(&journal)
            .ok()
            .and_then(|b| serde_json::from_slice::<(usize, usize)>(&b).ok())
            .filter(|&(c, k)| c == count && k <= count && merged.exists())
            .map_or(0, |(_, k)| k)
    } else {
        0
    };
    let chunks: Vec<_> = (0..count)
        .map(|i| work.join(format!("chunk-{count}-{i}")))
        .collect();
    // Segments of another layout are leftovers: free the space.
    for f in fs::read_dir(work).map_err(disk)?.flatten() {
        let n = f.file_name().to_string_lossy().into_owned();
        if n.starts_with("chunk-") && !n.starts_with(&format!("chunk-{count}-")) {
            let _ = fs::remove_file(f.path());
        }
    }
    if !same {
        let _ = fs::remove_file(&merged);
        let _ = fs::remove_file(&journal);
        // Invalidate every layout, including checkpoints from a previous fallback.
        for f in fs::read_dir(work).map_err(disk)? {
            let f = f.map_err(disk)?;
            if f.file_name().to_string_lossy().starts_with("chunk-") {
                fs::remove_file(f.path()).map_err(disk)?;
            }
        }
        save_json(&checkpoint, &identity)?;
    }
    let stop = AtomicBool::new(false);
    let done = AtomicU64::new(offset(merged_upto));
    let received = AtomicU64::new(0);
    thread::scope(|scope| -> Result<()> {
        let mut tasks = Vec::new();
        let jobs: Vec<(&PathBuf, Option<(u64, u64)>)> = chunks
            .iter()
            .enumerate()
            .filter(|(i, _)| *i >= merged_upto)
            .map(|(i, path)| {
                let bounds = segmented.then(|| {
                    (
                        r.size / count as u64 * i as u64,
                        if i + 1 == count { r.size } else { r.size / count as u64 * (i + 1) as u64 },
                    )
                });
                (path, bounds)
            })
            .collect();
        let (stop, done, received) = (&stop, &done, &received);
        if parallel {
            for (path, bounds) in jobs {
                tasks.push(scope.spawn(move || write_range(agent, r, path, bounds, stop, done, received)));
            }
        } else {
            tasks.push(scope.spawn(move || {
                for (path, bounds) in jobs {
                    write_range(agent, r, path, bounds, stop, done, received)?;
                }
                Ok(())
            }));
        }
        let mut previous = (Instant::now(), received.load(Ordering::Relaxed));
        while tasks.iter().any(|t| !t.is_finished()) {
            thread::sleep(Duration::from_millis(200));
            let n = done.load(Ordering::Relaxed);
            let network_bytes = received.load(Ordering::Relaxed);
            let speed =
                (network_bytes.saturating_sub(previous.1) as f64 / previous.0.elapsed().as_secs_f64()) as u64;
            previous = (Instant::now(), network_bytes);
            if !report(Progress {
                done: n,
                total: r.size,
                speed,
                connections: if parallel { count as u64 } else { 1 },
                ..Default::default()
            }) {
                stop.store(true, Ordering::Relaxed);
                return Err("Paused".into());
            }
        }
        for task in tasks {
            task.join()
                .map_err(|_| "NETWORK: transfer worker stopped.")??;
        }
        Ok(())
    })?;
    if count == 1 {
        return Ok(chunks[0].clone());
    }
    // Join the segments into one file. Each is deleted as soon as it is in, so the disk needs
    // room for one extra segment, not a second copy of the whole file. Progress is reported so
    // the bar keeps moving while this runs.
    let mut out = fs::OpenOptions::new().write(true).create(true).truncate(false).open(&merged).map_err(disk)?;
    out.set_len(offset(merged_upto)).map_err(disk)?;
    out.seek(SeekFrom::Start(offset(merged_upto))).map_err(disk)?;
    let mut buf = vec![0u8; 8 << 20];
    let mut copied = offset(merged_upto);
    let mut last = (Instant::now(), copied);
    for k in merged_upto..count {
        let mut src = fs::File::open(&chunks[k]).map_err(disk)?;
        if src.metadata().map_err(disk)?.len() != offset(k + 1) - offset(k) {
            return Err("PARTS_INCOMPLETE: a downloaded segment has the wrong size.".into());
        }
        loop {
            let n = src.read(&mut buf).map_err(disk)?;
            if n == 0 {
                break;
            }
            out.write_all(&buf[..n]).map_err(disk)?;
            copied += n as u64;
            if last.0.elapsed() >= Duration::from_millis(400) {
                let speed = (copied - last.1) as f64 / last.0.elapsed().as_secs_f64();
                last = (Instant::now(), copied);
                if !report(Progress { done: copied, total: r.size, speed: speed as u64, phase: "merge", ..Default::default() }) {
                    return Err("Paused".into());
                }
            }
        }
        out.sync_all().map_err(disk)?;
        save_json(&journal, &(count, k + 1))?;
        fs::remove_file(&chunks[k]).map_err(disk)?;
    }
    Ok(merged)
}
fn check_file(path: &Path, name: &str, size: u64) -> Result<()> {
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(1); // A writer must have closed its handle.
    }
    let mut f = options.open(path).map_err(disk)?;
    if size == 0 || f.metadata().map_err(disk)?.len() != size {
        return Err("PARTS_INCOMPLETE: local and remote sizes differ.".into());
    }
    let mut prefix = [0; 512];
    let n = f.read(&mut prefix).map_err(disk)?;
    let text = String::from_utf8_lossy(&prefix[..n])
        .trim_start_matches('\u{feff}')
        .trim_start()
        .to_ascii_lowercase();
    if text.starts_with("<!doctype html")
        || text.starts_with("<html")
        || text.starts_with("<?xml") && text.contains("html")
    {
        return Err("EXPIRED_LINK: downloaded file is a web page.".into());
    }
    if name.to_ascii_lowercase().ends_with(".rar") && !prefix[..n].starts_with(b"Rar!\x1a\x07") {
        return Err("EXPIRED_LINK: missing RAR signature.".into());
    }
    Ok(())
}

fn idm(st: &Downloads, job: &Job, r: &Remote, work: &Path, name: &str) -> Result<PathBuf> {
    let path = work.join(name);
    let sent = work.join("idm-sent");
    if !sent.exists() {
        let exe = idm_exe().ok_or("IDM is unavailable.")?;
        let mut cmd = Command::new(exe);
        cmd.arg("/d")
            .arg(&r.url)
            .arg("/p")
            .arg(work)
            .arg("/f")
            .arg(name)
            .arg("/n");
        let status = cmd.status().map_err(disk)?;
        if !status.success() {
            return Err("HOSTER_UNAVAILABLE: IDM refused the file.".into());
        }
        fs::write(&sent, b"sent").map_err(disk)?;
    }
    let mut last = 0;
    let mut changed = Instant::now();
    loop {
        let size = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        {
            let mut jobs = st.jobs.lock().unwrap();
            let j = jobs.iter_mut().find(|j| j.id == job.id).ok_or("Removed")?;
            if j.stage == Stage::Pausing { return Err("Paused".into()); }
            j.progress.done = size;
            j.progress.total = r.size;
        }
        if size != last {
            last = size;
            changed = Instant::now();
        }
        if size == r.size {
            match check_file(&path, name, r.size) {
                Ok(()) => return Ok(path),
                Err(e) if e.starts_with("EXPIRED_LINK") => return Err(e),
                Err(_) => (),
            }
        }
        if size > r.size || size != 0 && changed.elapsed() > Duration::from_secs(30) {
            return Err("PARTS_INCOMPLETE: IDM produced an incomplete file.".into());
        }
        if size == 0 && changed.elapsed() > Duration::from_secs(30) && !idm_has(&r.url) {
            fs::remove_file(&sent).map_err(disk)?;
            return Err("HOSTER_UNAVAILABLE: IDM did not accept the file.".into());
        }
        thread::sleep(Duration::from_millis(500));
    }
}

/// Bytes already in a part's segment files.
fn work_bytes(work: &Path) -> u64 {
    fs::read_dir(work)
        .map(|d| {
            d.flatten()
                .filter(|f| f.file_name().to_string_lossy().starts_with("chunk-"))
                .filter_map(|f| f.metadata().ok())
                .map(|m| m.len())
                .sum()
        })
        .unwrap_or(0)
}

/// Resolve a mirror. When the background attempt fails on a host that can ask for a check, open
/// the visible window once so the person can pass it, then carry on with the link it produced.
fn resolve_or_verify(st: &Downloads, job: &Job, source: &str, asked: &mut bool) -> Result<(String, Option<String>)> {
    match hosters::resolve(source) {
        Err(e) if !*asked && hosters::can_verify(source) => {
            *asked = true;
            st.edit(&job.id, |j| {
                j.detail = "The download site wants a quick check. Tick it in the window Hilt opened; the download continues by itself.".into();
                Ok(())
            })?;
            hosters::verify_host(source).map_err(|v| format!("{e} (check: {v})"))?;
            let link = hosters::resolve(source);
            let _ = st.edit(&job.id, |j| {
                j.detail.clear();
                Ok(())
            });
            link
        }
        other => other,
    }
}

fn retryable(e: &str) -> bool {
    [
        "NETWORK",
        "EXPIRED_LINK",
        "HOSTER_RATE_LIMITED",
        "HOSTER_UNAVAILABLE",
        "RANGE",
        "PARTS_INCOMPLETE",
    ]
    .iter()
    .any(|s| e.starts_with(s))
}

pub(super) fn download(st: &Downloads, job: &Job, dir: &Path) -> Result<()> {
    validate_files(&job.files)?;
    let agent = client();
    let mut used = std::collections::HashMap::new();
    let mut damaged = Vec::new();
    for (i, f) in job.files.iter().enumerate() {
        if let Some(r) = verified(dir, i, f) {
            used.insert(r.direct, i);
        } else if receipt(dir, i).exists() {
            fs::remove_file(receipt(dir, i)).map_err(disk)?;
            damaged.push((i + 1).to_string());
        }
    }
    if !damaged.is_empty() {
        return Err(format!(
            "PARTS_INCOMPLETE: check parts {}. Retry to repair.",
            damaged.join(", ")
        ));
    }
    for (i, f) in job.files.iter().enumerate() {
        if verified(dir, i, f).is_some() {
            continue;
        }
        let work = dir.join(format!(".part-{}.work", i + 1));
        fs::create_dir_all(&work).map_err(disk)?;
        let mut refreshed = false;
        let mut asked = false;
        let mut single = false;
        let mut last = String::new();
        // Four tries for a part, but a try that moved the download forward doesn't count:
        // some hosts drop connections every few minutes, and each retry resumes.
        let mut attempt = 0;
        let mut resumed = 0;
        while attempt < 4 {
            let before = work_bytes(&work);
            st.phase(&job.id, Stage::Downloading)?;
            st.edit(&job.id, |j| {
                j.received = i;
                j.detail = format!("Resolving part {}/{}", i + 1, job.files.len());
                Ok(())
            })?;
            let source = &f.urls[attempt % f.urls.len()];
            let result = (|| -> Result<()> {
                let (url, referer) = resolve_or_verify(st, job, source, &mut asked)?;
                let r = Remote::inspect(&agent, url, referer.or_else(|| f.referer.clone()))?;
                let mut identity = Url::parse(&r.url).map_err(err)?;
                identity.set_fragment(None);
                if let Some(other) = used.get(identity.as_str()) {
                    return Err(format!(
                        "PARTS_INCOMPLETE: parts {} and {} resolved to the same file.",
                        other + 1,
                        i + 1
                    ));
                }
                let final_path = dir.join(&f.name);
                st.edit(&job.id, |j| {
                    j.detail.clear();
                    Ok(())
                })?;
                let legacy = attempt == 0
                    && (job.received > i || job.idm_sent)
                    && check_file(&final_path, &f.name, r.size).is_ok();
                if !legacy {
                    // Check the space before spending hours: what is still to download, one
                    // segment of working room for joining the parts, and a 2 GB reserve.
                    let need = r.size.saturating_sub(work_bytes(&work)) + r.size / 16 + (2u64 << 30);
                    if let Ok(free) = free_bytes(dir) && free < need {
                        let gb = |b: u64| b as f64 / (1u64 << 30) as f64;
                        return Err(format!(
                            "DISK_FULL: Not enough space here: {:.0} GB free, about {:.0} GB needed (the download, working room and a 2 GB reserve). Press Change folder and pick a drive with more space.",
                            gb(free), gb(need)
                        ));
                    }
                }
                let path = if legacy {
                    final_path.clone()
                } else if job.engine == Engine::Idm && r.referer.is_none() {
                    idm(st, job, &r, &work, &f.name)?
                } else {
                    transfer(&agent, &r, &work, single, |p| {
                        let mut jobs = st.jobs.lock().unwrap();
                        let Some(j) = jobs.iter_mut().find(|j| j.id == job.id) else {
                            return false;
                        };
                        j.progress = p;
                        j.stage != Stage::Pausing
                    })?
                };
                let after = Remote::inspect(&agent, r.url.clone(), r.referer.clone())?;
                if after.size != r.size || after.validator != r.validator {
                    return Err("EXPIRED_LINK: remote file changed during transfer.".into());
                }
                check_file(&path, &f.name, after.size)?;
                if path != final_path {
                    fs::rename(&path, &final_path).map_err(disk)?;
                }
                let record = Receipt {
                    name: f.name.clone(),
                    source: f.urls.clone(),
                    direct: identity.to_string(),
                    size: r.size,
                };
                save_json(&receipt(dir, i), &record)?;
                used.insert(record.direct, i);
                let stamp = revision(&r.url, r.referer.as_deref()).ok();
                st.edit(&job.id, |j| {
                    j.received = i + 1;
                    j.revisions.resize(i + 1, None);
                    j.revisions[i] = stamp;
                    Ok(())
                })?;
                Ok(())
            })();
            match result {
                Ok(()) => {
                    let _ = fs::remove_dir_all(&work);
                    last.clear();
                    break;
                }
                Err(e) if retryable(&e) => {
                    if e.starts_with("EXPIRED_LINK") && refreshed {
                        return Err(e);
                    }
                    if e.starts_with("EXPIRED_LINK") {
                        refreshed = true;
                    }
                    if e.starts_with("RANGE") {
                        single = true;
                        // Persist the downgrade so future sessions don't retry parallel ranges.
                        let _ = fs::write(work.join("single.flag"), b"1");
                    }
                    if e.starts_with("PARTS_INCOMPLETE") || e.starts_with("EXPIRED_LINK") {
                        // A new response must not reuse the rejected body or its range map.
                        for entry in fs::read_dir(&work).map_err(disk)? {
                            let entry = entry.map_err(disk)?;
                            if entry.file_type().map_err(disk)?.is_file() {
                                fs::remove_file(entry.path()).map_err(disk)?;
                            }
                        }
                    }
                    hosters::forget(source);
                    let moved = e.starts_with("NETWORK") && work_bytes(&work) > before;
                    last = e;
                    if moved && resumed < 200 {
                        resumed += 1;
                        thread::sleep(Duration::from_secs(1));
                        continue;
                    }
                    if attempt < 3 {
                        thread::sleep(Duration::from_secs(1 << attempt));
                    }
                    attempt += 1;
                }
                Err(e) => return Err(e),
            }
        }
        if !last.is_empty() {
            return Err(format!("{last} (part {})", i + 1));
        }
    }
    gate(dir, &job.files)
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::net::{TcpListener, TcpStream};
    use std::sync::Arc;

    struct Server {
        addr: std::net::SocketAddr,
        stop: Arc<AtomicBool>,
        worker: Option<thread::JoinHandle<()>>,
    }
    impl Server {
        fn new(mut handler: impl FnMut(String, String, &mut TcpStream) + Send + 'static) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = listener.local_addr().unwrap();
            let stop = Arc::new(AtomicBool::new(false));
            let quit = stop.clone();
            let worker = thread::spawn(move || {
                for s in listener.incoming() {
                    if quit.load(Ordering::Relaxed) {
                        break;
                    }
                    let mut s = s.unwrap();
                    let mut headers = BufReader::new(&s)
                        .lines()
                        .map_while(std::result::Result::ok);
                    let path = headers
                        .next()
                        .unwrap()
                        .split_whitespace()
                        .nth(1)
                        .unwrap()
                        .to_string();
                    let range = headers
                        .take_while(|s| !s.is_empty())
                        .find_map(|s| {
                            s.to_ascii_lowercase()
                                .strip_prefix("range: bytes=")
                                .map(str::to_owned)
                        })
                        .unwrap_or_default();
                    handler(path, range, &mut s);
                }
            });
            Self {
                addr,
                stop,
                worker: Some(worker),
            }
        }
        fn url(&self, i: usize) -> String {
            format!("http://{}/{i}", self.addr)
        }
    }
    impl Drop for Server {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Relaxed);
            let _ = TcpStream::connect(self.addr);
            self.worker.take().unwrap().join().unwrap();
        }
    }
    fn response(s: &mut TcpStream, range: &str, bytes: &[u8], cut: bool) {
        let (a, b) = range
            .split_once('-')
            .map(|(a, b)| (a.parse::<usize>().unwrap(), b.parse::<usize>().unwrap()))
            .unwrap_or((0, bytes.len() - 1));
        let status = if range.is_empty() {
            "200 OK"
        } else {
            "206 Partial Content"
        };
        write!(s,"HTTP/1.1 {status}\r\nContent-Range: bytes {a}-{b}/{}\r\nContent-Length: {}\r\nETag: \"same\"\r\nConnection: close\r\n\r\n",bytes.len(),b-a+1).unwrap();
        let _ = s.write_all(&bytes[a..if cut { a + 1024 } else { b + 1 }]);
    }
    #[test]
    fn three_parts_html_then_resume_and_truncation_gate() {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let log = calls.clone();
        let mut html = true;
        let server = Server::new(move |path, range, s| {
            log.lock().unwrap().push((path.clone(), range.clone()));
            if path == "/3" && range != "0-0" && html {
                html = false;
                s.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: Text/HTML; charset=utf-8\r\nContent-Length: 6\r\nConnection: close\r\n\r\n<html>").unwrap();
            } else {
                response(s, &range, &vec![path.as_bytes()[1]; 20480], false);
            }
        });
        let root = tempfile::tempdir().unwrap();
        let st = Downloads::load(root.path().join("state")).unwrap();
        let files = (1..=3)
            .map(|i| DownloadFile {
                name: format!("part{i}.bin"),
                urls: vec![server.url(i)],
                referer: None,
            })
            .collect::<Vec<_>>();
        enqueue(
            &st,
            "fixture",
            vec![],
            files.clone(),
            root.path().into(),
            Engine::Hilt,
            false,
        )
        .unwrap();
        let job = st.jobs.lock().unwrap()[0].clone();
        let dir = job.folder.join("Files");
        fs::create_dir(&dir).unwrap();
        let mut first = job.clone();
        first.files.truncate(1);
        download(&st, &first, &dir).unwrap();
        drop(st);
        let recovered = Downloads::load(root.path().join("state")).unwrap();
        let saved = recovered.jobs.lock().unwrap()[0].clone();
        calls.lock().unwrap().clear();
        download(&recovered, &saved, &dir).unwrap();
        assert!(calls.lock().unwrap().iter().all(|(p, _)| p != "/1"));
        assert_eq!(fs::read(dir.join("part3.bin")).unwrap(), vec![b'3'; 20480]);
        fs::OpenOptions::new()
            .write(true)
            .open(dir.join("part3.bin"))
            .unwrap()
            .set_len(10240)
            .unwrap();
        assert_eq!(
            gate(&dir, &files).unwrap_err(),
            "PARTS_INCOMPLETE: check parts 3."
        );
        assert!(
            download(&recovered, &saved, &dir)
                .unwrap_err()
                .contains("parts 3")
        );
        download(&recovered, &saved, &dir).unwrap();
        gate(&dir, &files).unwrap();
    }
    #[test]
    fn network_interruption_preserves_partial_range() {
        let mut requests = Vec::new();
        let server = Server::new(move |_, range, s| {
            requests.push(range.clone());
            response(s, &range, &vec![13; 8192], requests.len() == 2);
            if requests.len() == 3 {
                assert_eq!(range, "1024-8191");
            }
        });
        let root = tempfile::tempdir().unwrap();
        let agent = client();
        let r = Remote::inspect(&agent, server.url(1), None).unwrap();
        assert!(transfer(&agent, &r, root.path(), false, |_| true).is_err());
        let out = transfer(&agent, &r, root.path(), false, |_| true).unwrap();
        assert_eq!(fs::read(out).unwrap(), vec![13; 8192]);
    }
    #[test]
    fn resume_survives_a_new_signed_link() {
        // FuckingFast-style: no validator, and every resolve gives a different URL.
        let mut requests = Vec::new();
        let server = Server::new(move |_, range, s| {
            requests.push(range.clone());
            response(s, &range, &vec![7; 8192], requests.len() == 1);
            if requests.len() == 2 {
                assert_eq!(range, "1024-8191", "the second link must continue, not restart");
            }
        });
        let root = tempfile::tempdir().unwrap();
        let agent = client();
        let link = |t: &str| Remote { url: format!("{}?t={t}", server.url(1)), referer: None, size: 8192, ranges: true, validator: None };
        assert!(transfer(&agent, &link("first"), root.path(), false, |_| true).is_err());
        // An old-format checkpoint (size, validator, url) must still count as the same file.
        fs::write(root.path().join("identity"), format!("[8192,null,\"{}?t=first\"]", server.url(1))).unwrap();
        let out = transfer(&agent, &link("second"), root.path(), true, |_| true).unwrap();
        assert_eq!(fs::read(out).unwrap(), vec![7; 8192]);
    }

    #[test]
    fn rejects_error_response_before_writing() {
        for (status, ty, code) in [
            ("429 Too Many Requests", "text/plain", "HOSTER_RATE_LIMITED"),
            ("200 OK", "application/xhtml+xml", "EXPIRED_LINK"),
            ("403 Forbidden", "text/html", "EXPIRED_LINK"),
        ] {
            let server = Server::new(move |_, _, s| {
                write!(s,"HTTP/1.1 {status}\r\nContent-Type: {ty}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
            });
            let r = Remote {
                url: server.url(1),
                referer: None,
                size: 1,
                ranges: false,
                validator: None,
            };
            let root = tempfile::tempdir().unwrap();
            let p = root.path().join("out");
            assert!(
                write_range(
                    &client(),
                    &r,
                    &p,
                    None,
                    &AtomicBool::new(false),
                    &AtomicU64::new(0),
                    &AtomicU64::new(0)
                )
                .unwrap_err()
                .starts_with(code)
            );
            assert!(!p.exists());
        }
        assert!(disk(std::io::Error::from_raw_os_error(112)).starts_with("DISK_FULL"));
    }

    #[test]
    fn content_ranges_including_fuckingfast() {
        assert_eq!(content_range("bytes 0-0/524288000"), Some((0, 0, "524288000")));
        assert_eq!(content_range("bytes 0-524287999/524288000"), Some((0, 524287999, "524288000")));
        assert!(range_matches("bytes 100-199/1000", "100", 100, 199, 1000));
        // dl.fuckingfast.co: end always reported as the file's last byte, length is right.
        assert!(range_matches("bytes 100-999/1000", "100", 100, 199, 1000));
        assert!(!range_matches("bytes 100-999/1000", "900", 100, 199, 1000));
        assert!(!range_matches("bytes 0-199/1000", "200", 100, 199, 1000));
        assert!(!range_matches("bytes 100-199/2000", "100", 100, 199, 1000));
        assert!(!range_matches("", "100", 100, 199, 1000));
    }
}
