//! The domestic mirrors transport bytes, never authority. No user-supplied URL, creds or executable arguments.
use super::*;
use std::{
    collections::VecDeque,
    io::{Seek, SeekFrom, Write},
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
    time::Instant,
};
pub(super) const INDEX: &str = "launcher-components/releases-v5.json";
const SAMPLE: u64 = 512 * 1024;
fn good_transport(s: &str) -> bool {
    if s.starts_with("https://") {
        return true;
    }
    #[cfg(test)]
    if s.starts_with("http://127.0.0.1:") {
        return true;
    }
    false
}
fn net() -> R<ureq::Agent> {
    Ok(ureq::AgentBuilder::new()
        .tls_connector(Arc::new(native_tls::TlsConnector::new()?))
        .timeout_connect(Duration::from_secs(7))
        .timeout_read(Duration::from_secs(15))
        .timeout_write(Duration::from_secs(10))
        .user_agent("LifeAfter-V5/13")
        .build())
}
fn get_data(a: &ureq::Agent, url: &str, limit: u64) -> R<Vec<u8>> {
    if !good_transport(url) {
        return Err("需要 HTTPS".into());
    }
    let r = a.get(url).set("Accept-Encoding", "identity").call()?;
    if r.status() != 200 || !good_transport(r.get_url()) {
        return Err("清单响应无效".into());
    }
    let mut b = Vec::new();
    r.into_reader().take(limit + 1).read_to_end(&mut b)?;
    if b.len() as u64 > limit {
        return Err("清单超限".into());
    }
    Ok(b)
}
pub(super) fn index_with_key(env: &V, now: u64, key: &[u8; 32]) -> R {
    let o = env.as_object().ok_or("缺少签名发行清单")?;
    if o.len() != 2 {
        return Err("发行信封字段错误".into());
    }
    let e = env["payload"]
        .as_str()
        .filter(|s| s.len() <= 43700)
        .ok_or("签名发行清单过大")?;
    let body = STANDARD.decode(e)?;
    if body.len() > 32768 {
        return Err("签名发行清单过大".into());
    }
    let sig = env["signature"]
        .as_str()
        .filter(|s| s.len() == 88)
        .ok_or("缺少 Ed25519 签名")?;
    VerifyingKey::from_bytes(key)?
        .verify_strict(&body, &Signature::from_slice(&STANDARD.decode(sig)?)?)?;
    let m: V = serde_json::from_slice(&body)?;
    if m.as_object().map(|s| s.len()) != Some(9)
        || m["schema"] != 1
        || m["kind"] != "lifeafter-release-index-v5"
    {
        return Err("发行清单类型不符".into());
    }
    let ver = m["version"]
        .as_str()
        .and_then(|s| Version::parse(s).ok())
        .filter(|v| {
            v.major == 5 && v.pre.is_empty() && v.build.is_empty() && v.to_string() == m["version"]
        })
        .ok_or("发行版本不符")?;
    let start = m["publishedAt"].as_u64().ok_or("缺少发行时间")?;
    let end = m["expiresAt"].as_u64().ok_or("缺少到期时间")?;
    let n = format!("LifeAfterLauncher-Setup-{ver}.exe");
    if start > now.saturating_add(300)
        || end <= now
        || end <= start
        || end - start > 14 * 86400
        || m["name"] != n
        || !m["size"]
            .as_u64()
            .is_some_and(|n| (1024..=536870912).contains(&n))
        || !m["notes"].as_str().is_some_and(|x| x.len() <= 8192)
        || !m["sha256"].as_str().is_some_and(|x| {
            x.len() == 64
                && x.bytes()
                    .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
        })
    {
        return Err("发行清单无效或已过期".into());
    }
    if ver < Version::parse(VERSION)? {
        return Err("拒绝旧版镜像发行清单".into());
    }
    Ok(
        json!([{"tag_name":format!("v{ver}"),"draft":false,"prerelease":false,"body":m["notes"],"assets":[{"name":n,"size":m["size"],"digest":format!("sha256:{}",m["sha256"].as_str().unwrap()),"browser_download_url":format!("{GH}/v{ver}/{n}")}]}]),
    )
}
pub(super) fn mirror_index() -> R {
    let e: V = serde_json::from_slice(&get_data(&net()?, &format!("{GE}/{INDEX}"), 65536)?)?;
    let key = STANDARD.decode("MCowBQYDK2VwAyEAyLA7Dl2HW1h/otkg1SvmuZuyCXBeG8K/WKKtn1KlvI8=")?;
    index_with_key(
        &e,
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_secs(),
        key[12..].try_into()?,
    )
}
fn pick_version(state: &V) -> String {
    state["verifiedAsset"]["version"]
        .as_str()
        .and_then(|s| Version::parse(s).ok())
        .filter(|v| v.major == 5 && v.pre.is_empty() && v.build.is_empty())
        .unwrap_or_else(|| pe12::base_version())
        .to_string()
}
pub(super) fn order<'a>(pref: &str, chosen: &str) -> Vec<(&'a str, &'a str)> {
    if pref != "auto" {
        return [("github", GH), ("cnb", CNB), ("gitee", GE)]
            .into_iter()
            .filter(|x| x.0 == pref)
            .collect();
    }
    if chosen == "github" {
        vec![("github", GH), ("cnb", CNB), ("gitee", GE)]
    } else if chosen == "gitee" {
        vec![("gitee", GE), ("cnb", CNB), ("github", GH)]
    } else {
        vec![("cnb", CNB), ("gitee", GE), ("github", GH)]
    }
}
fn choose(cn: bool, g: u64, c: u64, e: u64) -> &'static str {
    if g == 0 && c == 0 {
        return if e > 0 { "gitee" } else { "cnb" };
    }
    if c == 0 {
        return "github";
    }
    if g == 0 {
        return "cnb";
    }
    if (cn && g >= 1048576 && g > c + c / 4) || (!cn && (g >= 1048576 || g >= c)) {
        "github"
    } else {
        "cnb"
    }
}
fn url(base: &str, version: &str) -> String {
    format!("{base}/v{version}/LifeAfterLauncher-Setup-{version}.exe")
}
fn sample(a: &ureq::Agent, url: &str) -> u64 {
    let t = Instant::now();
    let Ok(r) = a
        .get(url)
        .timeout(Duration::from_secs(4))
        .set("Range", "bytes=0-524287")
        .set("Accept-Encoding", "identity")
        .call()
    else {
        return 0;
    };
    if !good_transport(r.get_url()) || !matches!(r.status(), 200 | 206) {
        return 0;
    }
    let mut buf = Vec::new();
    if r.into_reader().take(SAMPLE).read_to_end(&mut buf).is_err()
        || buf.len() as u64 != SAMPLE
        || !buf.starts_with(b"MZ")
    {
        return 0;
    }
    (SAMPLE * 1000) / t.elapsed().as_millis().max(1) as u64
}
fn index_parts(s: &[u8], name: &str, size: Option<u64>) -> R<(u16, u64)> {
    let v: Vec<_> = std::str::from_utf8(s)?.split_whitespace().collect();
    if v.len() != 3 || v[0] != name {
        return Err("Gitee 分卷索引名称不匹配".into());
    }
    let count = v[1].parse::<u16>()?;
    let total = v[2].parse::<u64>()?;
    if !(1..=999).contains(&count)
        || !(1024..=536870912).contains(&total)
        || total < u64::from(count)
        || size.is_some_and(|s| s != total)
    {
        return Err("Gitee 分卷索引份数或总大小错误".into());
    }
    Ok((count, total))
}
pub(super) fn measure(pref: &str, version: &str) -> V {
    let (tx, rx) = std::sync::mpsc::channel();
    for (k, base) in [
        ("loc", "https://www.cloudflare.com/cdn-cgi/trace"),
        ("github", GH),
        ("cnb", CNB),
        ("gitee", GE),
    ] {
        if pref != "auto" && pref != k {
            continue;
        }
        let tx = tx.clone();
        let ver = version.to_owned();
        thread::spawn(move || {
            let Ok(a) = net() else { return };
            if k == "loc" {
                if let Ok(r) = a.get(base).timeout(Duration::from_secs(2)).call() {
                    let mut s = String::new();
                    let _ = r.into_reader().take(4096).read_to_string(&mut s);
                    if let Some(c) = s
                        .lines()
                        .find_map(|l| l.strip_prefix("loc="))
                        .filter(|s| s.len() == 2 && s.bytes().all(|b| b.is_ascii_uppercase()))
                    {
                        let _ = tx.send((format!("loc:{c}"), 0));
                    }
                }
            } else {
                let u = url(base, &ver);
                let mut b = sample(&a, &u);
                if b == 0 && k == "gitee" {
                    b = sample(&a, &format!("{u}.part001"))
                }
                let _ = tx.send((k.into(), b));
            }
        });
    }
    drop(tx);
    let end = Instant::now() + Duration::from_secs(7);
    let mut country = String::new();
    let mut rates = json!({});
    while let Ok((k, b)) = rx.recv_timeout(end.saturating_duration_since(Instant::now())) {
        if let Some(c) = k.strip_prefix("loc:") {
            country = c.to_string()
        } else {
            rates[&k] = json!(b)
        }
    }
    let rate = |k: &str| rates[k].as_u64().unwrap_or(0);
    let chosen = if pref == "auto" {
        choose(country == "CN", rate("github"), rate("cnb"), rate("gitee"))
    } else {
        pref
    };
    let loc = if country == "CN" {
        "中国大陆"
    } else if country.is_empty() {
        "地区未知"
    } else {
        "境外出口"
    };
    let b = rate(chosen);
    let label = match chosen {
        "github" => "GitHub",
        "gitee" => "Gitee",
        _ => "CNB",
    };
    json!({"source":chosen,"version":version,"preference":pref,"sampleBytes":SAMPLE,"rates":rates,"available":b>0,
        "detail":if b>0{format!("{loc} · {label} 实测 {:.2} MiB/s · v{version}",b as f64/1048576.)}else{format!("{label} 测速未完成，下载时{} · v{version}",if pref=="auto"{"按序回退"}else{"仅使用所选线路"})}})
}
pub(super) fn probe() {
    if test() || !installer::automatic_supported() {
        return;
    }
    let v = state();
    let pref = v["updateSource"].as_str().unwrap_or("auto").to_owned();
    let ver = pick_version(&v);
    let id = {
        let mut n = ROUTE.lock().unwrap();
        *n += 1;
        let _ = put(
            "downloadRoute",
            json!({"source":"checking","detail":"正在检测目标包线路和速度…"}),
        );
        *n
    };
    emit("update", &V::Null);
    thread::spawn(move || {
        let r = measure(&pref, &ver);
        let guard = ROUTE.lock().unwrap();
        if *guard == id {
            let _ = put("downloadRoute", r);
            emit("update", &V::Null)
        }
    });
}
struct Scratch {
    p: PathBuf,
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.p);
    }
}
fn scratch(dir: &Path) -> R<(Scratch, fs::File)> {
    let p = dir.join(format!("{}.partial", uuid::Uuid::new_v4()));
    let f = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .read(true)
        .open(&p)?;
    Ok((Scratch { p }, f))
}
fn finish(mut f: fs::File, p: &Path, to: &Path, sz: u64, digest: &str) -> R<()> {
    f.flush()?;
    if f.metadata()?.len() != sz {
        return Err("更新包大小不符".into());
    }
    f.rewind()?;
    let mut prefix = [0u8; 2];
    f.read_exact(&mut prefix)?;
    if &prefix != b"MZ" {
        return Err("安装包文件头不符".into());
    }
    f.rewind()?;
    let mut h = Sha256::new();
    let mut b = [0u8; 65536];
    loop {
        let n = f.read(&mut b)?;
        if n == 0 {
            break;
        }
        h.update(&b[..n])
    }
    let got = h
        .finalize()
        .iter()
        .map(|x| format!("{x:02x}"))
        .collect::<String>();
    if got != digest {
        return Err("整包 SHA-256 与可信发行清单不符".into());
    }
    f.sync_all()?;
    drop(f);
    fs::rename(p, to)?;
    Ok(())
}
fn piece(
    a: &ureq::Agent,
    url: &str,
    lo: u64,
    hi: u64,
    total: u64,
    meter: &AtomicU64,
    stop: &AtomicBool,
) -> R<Vec<u8>> {
    let r = a
        .get(url)
        .set("Range", &format!("bytes={lo}-{}", hi - 1))
        .set("Accept-Encoding", "identity")
        .call()?;
    if !good_transport(r.get_url())
        || r.status() != 206
        || r.header("Content-Range") != Some(&format!("bytes {lo}-{}/{total}", hi - 1))
    {
        return Err("不支持所需分段响应".into());
    }
    let mut b = Vec::new();
    let mut buf = [0u8; 65536];
    let mut stream = r.into_reader().take(hi - lo + 1);
    while !stop.load(Ordering::Relaxed) {
        let n = stream.read(&mut buf)?;
        if n == 0 {
            break;
        }
        b.extend_from_slice(&buf[..n]);
        meter.fetch_add(n as u64, Ordering::Relaxed);
    }
    if b.len() as u64 != hi - lo {
        return Err("分块未完整收到".into());
    }
    Ok(b)
}
fn state13(v: &mut V, n: usize, mode: &str, msg: &str, seen: u64, total: u64, t: Instant) {
    v["receivedBytes"] = json!(seen);
    v["expectedBytes"] = json!(total);
    v["activeThreads"] = json!(n);
    v["downloadMode"] = json!(mode);
    v["message"] = json!(msg);
    v["progress"] = json!((seen * 100 / total).min(99));
    v["bytesPerSecond"] = json!(seen as f64 / t.elapsed().as_secs_f64().max(0.01));
    emit_download(v);
}
pub(super) fn transfer(
    k: &str,
    url: &str,
    a: &V,
    dir: &Path,
    dest: &Path,
    v: &mut V,
    requested: usize,
    chunk: u64,
) -> R<()> {
    let alt = if k == "github" && v["updateSource"] == "auto" && v["transferAttempt"] == 1 {
        Some(self::url(CNB, a["version"].as_str().unwrap_or("")))
    } else {
        None
    };
    transport(k, url, a, dir, dest, v, requested, chunk, alt.as_deref())
}
fn transport(
    k: &str,
    url: &str,
    a: &V,
    dir: &Path,
    dest: &Path,
    v: &mut V,
    requested: usize,
    chunk: u64,
    alt: Option<&str>,
) -> R<()> {
    let name = a["name"].as_str().ok_or("安装包名称缺失")?;
    let sz = a["size"]
        .as_u64()
        .filter(|x| (1024..=536870912).contains(x))
        .ok_or("安装包大小无效")?;
    let digest = a["digest"].as_str().ok_or("缺少发行摘要")?;
    let http = net()?;
    let (s, mut f) = scratch(dir)?;
    let net_started = Instant::now();
    let mut n = requested.clamp(1, 16);
    let mut received = 0u64;
    if k == "cnb" && n > 1 || k == "github" && sz >= 8 * 1024 * 1024 {
        if k == "github" {
            n = 2
        }
        let step = (sz / n as u64).clamp(262144, chunk.clamp(262144, 4194304));
        let mut todo = VecDeque::new();
        let mut p = 0;
        while p < sz {
            let q = (p + step).min(sz);
            todo.push_back((p, q));
            p = q;
        }
        let mut attempt = 0;
        let mut samples = 0u8;
        let mut retry_at = net_started;
        while !todo.is_empty() {
            let jobs = todo.drain(..n.min(todo.len())).collect::<Vec<_>>();
            let mut failed = false;
            state13(
                v,
                n,
                "ranged",
                if attempt == 0 {
                    "正在分段下载安装包"
                } else {
                    "连接不稳定，降低并发并续传未完成的分块"
                },
                received,
                sz,
                net_started,
            );
            let net_bytes = AtomicU64::new(0);
            let stopped = AtomicBool::new(false);
            let results = thread::scope(|scope| {
                let (tx, rx) = std::sync::mpsc::channel();
                for (idx, &(lo, hi)) in jobs.iter().enumerate() {
                    let tx = tx.clone();
                    let h = &http;
                    let count = &net_bytes;
                    let stop = &stopped;
                    scope.spawn(move || {
                        let b = piece(h, url, lo, hi, sz, count, stop).ok();
                        let _ = tx.send((idx, b));
                    });
                }
                drop(tx);
                let mut out = vec![None; jobs.len()];
                let mut done = 0;
                let mut last_emit = Instant::now();
                let mut last_net = received;
                while done < jobs.len() {
                    match rx.recv_timeout(Duration::from_millis(120)) {
                        Ok((idx, b)) => {
                            out[idx] = b;
                            done += 1
                        }
                        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                        Err(_) => {}
                    }
                    let seen = received + net_bytes.load(Ordering::Relaxed);
                    if last_emit.elapsed() >= Duration::from_millis(240) {
                        let secs = last_emit.elapsed().as_secs_f64();
                        state13(
                            v,
                            n,
                            "ranged",
                            "正在分段下载安装包",
                            seen.min(sz),
                            sz,
                            net_started,
                        );
                        v["bytesPerSecond"] =
                            json!((seen.saturating_sub(last_net) as f64 / secs.max(0.01)) as u64);
                        emit_download(v);
                        last_net = seen;
                        last_emit = Instant::now();
                    }
                    if samples < 2 && Instant::now() >= retry_at
                        && !stopped.load(Ordering::Relaxed)
                        && alt.is_some()
                        && sz >= 8 * 1024 * 1024
                        && net_started.elapsed() >= Duration::from_secs(12)
                        && seen < sz / 5
                    {
                        let rate =
                            (seen as f64 / net_started.elapsed().as_secs_f64().max(0.01)) as u64;
                        if rate < 524288 {
                            samples += 1;
                            // A fresh pool avoids a reused upstream connection during a stalled transfer.
                            let speed = net().ok().map(|a| sample(&a, alt.unwrap())).unwrap_or(0);
                            if speed != 0 { samples = 2; }
                            retry_at = Instant::now() + Duration::from_secs(2);
                            if speed > 0 && speed > rate + rate / 2 {
                                stopped.store(true, Ordering::Relaxed);
                                v["message"] = json!("GitHub 持续较慢，已实测到更快的 CNB 线路");
                                emit_download(v);
                            }
                        }
                    }
                }
                out
            });
            if stopped.load(Ordering::Relaxed) {
                return Err("GitHub 持续低速，CNB 实测更快，切换并重新校验整包".into());
            }
            for ((lo, hi), bytes) in jobs.into_iter().zip(results) {
                if let Some(b) = bytes {
                    f.seek(SeekFrom::Start(lo))?;
                    f.write_all(&b)?;
                    received += b.len() as u64;
                    state13(v, n, "ranged", "正在下载安装包", received, sz, net_started)
                } else {
                    failed = true;
                    todo.push_back((lo, hi));
                }
            }
            if failed {
                attempt += 1;
                if n <= 2 || attempt > 4 {
                    break;
                }
                n /= 2;
            }
        }
        if todo.is_empty() {
            return finish(f, &s.p, dest, sz, digest);
        }
        f.set_len(0)?;
        f.rewind()?;
        received = 0;
    }
    let start = Instant::now();
    state13(v, 1, "stream", "正在尝试单连接下载", received, sz, start);
    let stream = |response: ureq::Response,
                  f: &mut fs::File,
                  v: &mut V,
                  seen: &mut u64,
                  mode: &str,
                  msg: &str|
     -> R<()> {
        if response.status() != 200 || !good_transport(response.get_url()) {
            return Err("下载响应无效".into());
        }
        let before = *seen;
        let mut buf = [0u8; 65536];
        let mut rd = response.into_reader().take(sz - *seen + 1);
        if before == 0 {
            let mut magic = [0u8; 2];
            rd.read_exact(&mut magic)?;
            if &magic != b"MZ" {
                return Err("服务器未返回安装包".into());
            }
            f.write_all(&magic)?;
            *seen += 2;
        }
        let mut clock = Instant::now();
        loop {
            let n = rd.read(&mut buf)?;
            if n == 0 {
                break;
            }
            if *seen + n as u64 > sz {
                return Err("下载超出已校验总长".into());
            }
            f.write_all(&buf[..n])?;
            *seen += n as u64;
            if clock.elapsed() >= Duration::from_millis(120) || *seen == sz {
                state13(v, 1, mode, msg, *seen, sz, start);
                clock = Instant::now();
            }
        }
        if *seen == before {
            return Err("收到空文件".into());
        }
        Ok(())
    };
    let whole = http
        .get(url)
        .set("Accept-Encoding", "identity")
        .call()
        .map_err(|e| e.to_string())
        .and_then(|r| {
            stream(
                r,
                &mut f,
                v,
                &mut received,
                "stream",
                "正在单连接下载安装包",
            )
            .map_err(|e| e.to_string())
        });
    if whole.is_ok() {
        return finish(f, &s.p, dest, sz, digest);
    }
    if k != "gitee" {
        return Err(whole.unwrap_err().into());
    }
    let parent = url.rsplit_once('/').ok_or("安装包地址无效")?.0;
    let (count, _) = index_parts(
        &get_data(&http, &format!("{parent}/PARTS.txt"), 512)?,
        name,
        Some(sz),
    )?;
    f.set_len(0)?;
    f.rewind()?;
    received = 0;
    for i in 1..=count {
        let msg = format!("正在下载 Gitee 分卷 {i}/{count}");
        state13(v, 1, "parts", &msg, received, sz, start);
        let resp = http
            .get(&format!("{url}.part{i:03}"))
            .set("Accept-Encoding", "identity")
            .call()?;
        stream(resp, &mut f, v, &mut received, "parts", &msg)?;
    }
    finish(f, &s.p, dest, sz, digest)
}
#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};
    use std::sync::atomic::{AtomicBool, Ordering};
    use tiny_http::{Header, Response, Server};
    const N: &str = "LifeAfterLauncher-Setup-5.0.1.exe";
    fn fixture() -> Vec<u8> {
        let mut d: Vec<_> = (0..1048643).map(|n| (n % 239) as u8).collect();
        d[0] = 77;
        d[1] = 90;
        d
    }
    fn asset(d: &[u8]) -> V {
        json!({"name":N,"version":"5.0.1","size":d.len(),"digest":Sha256::digest(d).iter().map(|x|format!("{x:02x}")).collect::<String>(),"kind":"installed"})
    }
    struct Site {
        base: String,
        end: Arc<AtomicBool>,
        handle: Option<thread::JoinHandle<()>>,
        log: Arc<Mutex<Vec<String>>>,
    }
    impl Drop for Site {
        fn drop(&mut self) {
            self.end.store(true, Ordering::Relaxed);
            if let Some(j) = self.handle.take() {
                j.join().unwrap();
            }
        }
    }
    impl Site {
        fn new(d: Vec<u8>, mode: &'static str) -> Self {
            let server = Server::http("127.0.0.1:0").unwrap();
            let base = format!("http://{}", server.server_addr());
            let end = Arc::new(AtomicBool::new(false));
            let e = end.clone();
            let log = Arc::new(Mutex::new(vec![]));
            let l = log.clone();
            let j = thread::spawn(move || {
                let mut error_once = true;
                while !e.load(Ordering::Relaxed) {
                    let Some(q) = server.recv_timeout(Duration::from_millis(60)).unwrap() else {
                        continue;
                    };
                    let p = q.url().to_owned();
                    let range = q
                        .headers()
                        .iter()
                        .find(|h| h.field.equiv("Range"))
                        .map(|h| h.value.as_str().to_string());
                    l.lock()
                        .unwrap()
                        .push(format!("{p} {}", range.as_deref().unwrap_or("GET")));
                    let mut data = vec![];
                    let mut status = 200;
                    let mut hdr = None;
                    if p.ends_with("PARTS.txt") {
                        data = format!("{N} 2 {}", d.len()).into_bytes();
                    } else if p.ends_with(".part001") {
                        data = d[..d.len() / 2].to_vec()
                    } else if p.ends_with(".part002") {
                        if mode == "missing" {
                            status = 404
                        } else {
                            data = d[d.len() / 2..].to_vec()
                        }
                    } else if mode == "parts" || mode == "missing" {
                        status = 404
                    } else if mode == "dead" {
                        status = 503
                    } else if let Some(r) = range.filter(|_| mode != "stream") {
                        let (lo, hi) = r[6..].split_once('-').unwrap();
                        let lo: usize = lo.parse().unwrap();
                        let hi: usize = hi.parse().unwrap();
                        if mode == "retry" && lo == 262144 && error_once {
                            status = 429;
                            error_once = false
                        } else {
                            let hi = hi.min(d.len() - 1);
                            data = d[lo..=hi].to_vec();
                            status = 206;
                            hdr = Some(format!("bytes {lo}-{hi}/{}", d.len()));
                        }
                    } else {
                        data = d.clone();
                        if mode == "corrupt" {
                            let i = data.len() - 1;
                            data[i] ^= 1;
                        }
                    }
                    let mut resp = Response::from_data(data).with_status_code(status);
                    if let Some(val) = hdr {
                        resp.add_header(Header::from_bytes("Content-Range", val).unwrap());
                    }
                    let _ = q.respond(resp);
                }
            });
            Self {
                base,
                end,
                handle: Some(j),
                log,
            }
        }
    }
    fn temp() -> PathBuf {
        let p = std::env::temp_dir().join(format!("cdn13-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&p).unwrap();
        p
    }
    fn run(mode: &'static str, k: &str, n: usize) -> (bool, V, Vec<String>, PathBuf) {
        let d = fixture();
        let a = asset(&d);
        let site = Site::new(d.clone(), mode);
        let dir = temp();
        let dest = dir.join(N);
        let mut v = json!({"activeSource":k,"transferAttempt":1});
        let r = transfer(
            k,
            &format!("{}/{N}", site.base),
            &a,
            &dir,
            &dest,
            &mut v,
            n,
            262144,
        );
        if r.is_ok() {
            assert_eq!(fs::read(&dest).unwrap(), d)
        } else {
            assert!(!dest.exists())
        }
        assert!(fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .all(|f| !f.file_name().to_string_lossy().ends_with(".partial")));
        let log = site.log.lock().unwrap().clone();
        println!(
            "CDN13 {mode}/{k}: ok={} http={} active={} mode={} path={}",
            r.is_ok(),
            log.len(),
            v["activeThreads"],
            v["downloadMode"],
            dir.display()
        );
        (r.is_ok(), v, log, dir)
    }
    #[test]
    fn source_order_and_speed_rules() {
        assert_eq!(
            order("auto", "cnb").iter().map(|x| x.0).collect::<Vec<_>>(),
            ["cnb", "gitee", "github"]
        );
        assert_eq!(order("cnb", "github").len(), 1);
        assert_eq!(order("gitee", "cnb")[0].0, "gitee");
        assert_eq!(choose(true, 900000, 800000, 500000), "cnb");
        assert_eq!(choose(true, 2000000, 1300000, 0), "github");
        assert_eq!(choose(true, 0, 0, 500000), "gitee");
        assert_eq!(choose(true, 0, 0, 0), "cnb");
    }
    #[test]
    fn public_equivalent_probe_reads_payload() {
        let site = Site::new(fixture(), "ok");
        assert!(sample(&net().unwrap(), &format!("{}/{N}", site.base)) > 0);
        let mut bad = fixture();
        bad[0] = 0;
        let site = Site::new(bad, "ok");
        assert_eq!(sample(&net().unwrap(), &format!("{}/{N}", site.base)), 0);
    }
    #[test]
    fn cnb_multithread_range_response_and_resume() {
        let (ok, v, ls, _) = run("retry", "cnb", 4);
        assert!(ok);
        assert_eq!(v["downloadMode"], "ranged");
        assert_eq!(v["activeThreads"], 2);
        assert_eq!(
            ls.iter().filter(|s| s.contains("bytes=0-262143")).count(),
            1
        );
        assert_eq!(
            ls.iter()
                .filter(|s| s.contains("bytes=262144-524287"))
                .count(),
            2
        );
    }
    #[test]
    fn cnb_no_range_falls_to_stream() {
        let (ok, v, _, _) = run("stream", "cnb", 8);
        assert!(ok);
        assert_eq!(v["downloadMode"], "stream");
        assert_eq!(v["activeThreads"], 1);
    }
    #[test]
    fn gitee_parts_exact_and_missing_fail_closed() {
        assert!(run("parts", "gitee", 1).0);
        assert!(!run("missing", "gitee", 1).0);
        assert!(index_parts(b"bad 2 56789", N, Some(56789)).is_err());
        assert!(index_parts(format!("{N} 2 56789").as_bytes(), N, Some(56790)).is_err());
        assert!(index_parts(format!("{N} 1000 56789").as_bytes(), N, Some(56789)).is_err());
    }
    #[test]
    fn wrong_digest_rejected_and_manual_stream_ok() {
        assert!(!run("corrupt", "gitee", 1).0);
        assert!(run("ok", "github", 1).0);
        assert!(!run("dead", "cnb", 1).0);
    }
    #[test]
    fn two_mainland_routes_failover_authenticated_end_to_end() {
        let d = fixture();
        let a = asset(&d);
        let dead = Site::new(d.clone(), "dead");
        let mirror = Site::new(d.clone(), "parts");
        let dir = temp();
        let dest = dir.join(N);
        let mut attempts = vec![];
        let mut v = json!({});
        for (key, _) in order("auto", "cnb") {
            attempts.push(key);
            let host = if key == "cnb" {
                &dead.base
            } else {
                &mirror.base
            };
            v["activeSource"] = json!(key);
            v["transferAttempt"] = json!(attempts.len());
            if transfer(
                key,
                &format!("{host}/{N}"),
                &a,
                &dir,
                &dest,
                &mut v,
                1,
                262144,
            )
            .is_ok()
            {
                break;
            }
        }
        assert_eq!(attempts, ["cnb", "gitee"]);
        assert_eq!(v["downloadMode"], "parts");
        assert_eq!(v["transferAttempt"], 2);
        assert_eq!(d, fs::read(dest).unwrap());
    }
    fn sign(m: &V, k: &SigningKey) -> V {
        let b = serde_json::to_vec(m).unwrap();
        json!({"payload":STANDARD.encode(&b),"signature":STANDARD.encode(k.sign(&b).to_bytes())})
    }
    #[test]
    fn domestic_release_index_verifies_fresh_authentic_asset_and_worker_fields() {
        let key = SigningKey::from_bytes(&[42u8; 32]);
        let public = key.verifying_key().to_bytes();
        let t = 1798400000;
        let a = asset(&fixture());
        let v = json!({"schema":1,"kind":"lifeafter-release-index-v5","name":N,"size":a["size"],"sha256":a["digest"],"version":"5.0.1","notes":"test","publishedAt":t-20,"expiresAt":t+3600});
        let get = |m: &V, now| index_with_key(&sign(m, &key), now, &public);
        let z = get(&v, t).unwrap();
        let (n, r) = release_notice08::pick_release(&z).unwrap();
        assert_eq!(verified_asset_for(&n, r, "installed").unwrap(), a);
        assert!(get(&v, t + 3600).is_err());
        assert!(get(&v, t - 600).is_err());
        assert!(index_with_key(
            &sign(&v, &key),
            t,
            &SigningKey::from_bytes(&[41u8; 32])
                .verifying_key()
                .to_bytes()
        )
        .is_err());
        for (k, val) in [
            ("name", json!("other.exe")),
            ("size", json!(0)),
            ("sha256", json!("A".repeat(64))),
            ("version", json!("4.1.0")),
            ("extra", json!(1)),
            ("expiresAt", json!(t + 15 * 86400)),
        ] {
            let mut bad = v.clone();
            bad[k] = val;
            assert!(get(&bad, t).is_err())
        }
    }
}

#[cfg(test)]
mod slow13 {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;
    use std::sync::Mutex;
    use tiny_http::{Server,Response,Header};
    #[test]
    fn stalled_github_real_http_measures_cnb_before_switch_with_live_bytes() {
        let mut payload = vec![7u8; 8 * 1024 * 1024 + 15];
        payload[..2].copy_from_slice(b"MZ");
        let payload = Arc::new(payload);
        let srv = TcpListener::bind("127.0.0.1:0").unwrap();
        srv.set_nonblocking(true).unwrap();
        let root = format!("http://{}", srv.local_addr().unwrap());
        let end = Arc::new(AtomicBool::new(false));
        let e = end.clone();
        let requests = Arc::new(Mutex::new(vec![]));
        let seen = requests.clone();
        let data = payload.clone();
        let fast_server = Server::http("127.0.0.1:0").unwrap();
        let fast_url = format!("http://{}/fast",fast_server.server_addr());
        let fast_end = end.clone();
        let fast_seen = requests.clone();
        let fast_payload = payload.clone();
        let fast_worker = thread::spawn(move || {
            while !fast_end.load(Ordering::Relaxed) {
                let Some(request)=fast_server.recv_timeout(Duration::from_millis(100)).unwrap() else {continue};
                let expected=request.headers().iter().any(|h|h.field.equiv("Range")&&h.value.as_str()=="bytes=0-524287");
                let response=Response::from_data(fast_payload[..524288].to_vec()).with_status_code(if expected{206}else{400})
                     .with_header(Header::from_bytes("Content-Range",format!("bytes 0-524287/{}",fast_payload.len())).unwrap());
                fast_seen.lock().unwrap().push("fast".into());
                let _=request.respond(response);
            }
        });
        // Preflight the independent server so a scheduling/network fixture failure is not confused with route logic.
        let baseline=sample(&net().unwrap(),&fast_url);
        assert!(baseline > 262144, "fast loopback preflight did not actually transfer bytes: {baseline}");
        requests.lock().unwrap().clear();
        let worker = thread::spawn(move || {
            let mut handles = vec![];
            while !e.load(Ordering::Relaxed) {
                match srv.accept() {
                    Ok((mut stream, _)) => {
                        stream.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
                        stream.set_write_timeout(Some(Duration::from_secs(3))).unwrap();
                        stream.set_nodelay(true).unwrap();
                        let bytes = data.clone();
                        let e = e.clone();
                        let seen = seen.clone();
                        handles.push(thread::spawn(move||{let mut rd=BufReader::new(stream.try_clone().unwrap());let mut first=String::new();if rd.read_line(&mut first).is_err(){return}let fast=first.contains("/fast ");let mut range=None;loop{let mut ln=String::new();if rd.read_line(&mut ln).unwrap_or(0)==0||ln=="\r\n"{break}if let Some(k)=ln.to_ascii_lowercase().strip_prefix("range: bytes="){let mut p=k.trim().split('-');range=Some((p.next().unwrap().parse::<usize>().unwrap(),p.next().unwrap().parse::<usize>().unwrap()));}}
     seen.lock().unwrap().push(if fast{"fast".to_string()}else{"slow".to_string()});let Some((lo,hi))=range else{return};let head=format!("HTTP/1.1 206 Partial Content\r\nConnection: close\r\nContent-Range: bytes {lo}-{hi}/{}\r\nContent-Length: {}\r\n\r\n",bytes.len(),hi-lo+1);if stream.write_all(head.as_bytes()).is_err(){return}
     for chunk in bytes[lo..=hi].chunks(if fast{65536}else{4096}){if e.load(Ordering::Relaxed)||stream.write_all(chunk).is_err(){break}if !fast{thread::sleep(Duration::from_millis(150));}}
  }));
                    }
                    Err(_) => thread::sleep(Duration::from_millis(15)),
                }
            }
            for h in handles {
                let _ = h.join();
            }
        });
        let dir = std::env::temp_dir().join(format!("cdn13-slow-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let name = "LifeAfterLauncher-Setup-5.0.1.exe";
        let a = json!({"size":payload.len(),"version":"5.0.1","name":name,"digest":Sha256::digest(&*payload).iter().map(|v|format!("{v:02x}")).collect::<String>(),"kind":"installed"});
        let watch = Arc::new(AtomicBool::new(false));
        let w = watch.clone();
        let ticks = Arc::new(AtomicU64::new(0));
        let t = ticks.clone();
        let watch_thread = thread::spawn(move || {
            while !w.load(Ordering::Relaxed) {
                if take_release_progress().is_some_and(|v| {
                    v["downloadMode"] == "ranged"
                        && v["progress"].as_u64().unwrap_or(0) > 0
                        && v["bytesPerSecond"].as_f64().unwrap_or(0.) > 0.
                }) {
                    t.fetch_add(1, Ordering::Relaxed);
                }
                thread::sleep(Duration::from_millis(80));
            }
        });
        let mut v = json!({"activeSource":"github","transferAttempt":1,"updateSource":"auto"});
        let start = Instant::now();
        let res = transport(
            "github",
            &format!("{root}/slow"),
            &a,
            &dir,
            &dir.join(name),
            &mut v,
            1,
            4194304,
            Some(&fast_url),
        );
        watch.store(true, Ordering::Relaxed);
        end.store(true, Ordering::Relaxed);
        worker.join().unwrap();
        fast_worker.join().unwrap();
        watch_thread.join().unwrap();
        let note = res.unwrap_err().to_string();
        assert!(note.contains("CNB 实测更快"));
        assert!(ticks.load(Ordering::Relaxed) > 3);
        assert!(requests.lock().unwrap().iter().any(|s| s == "fast"));
        assert!(!dir.join(name).exists());
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
        println!(
            "真实慢线切换: {} 秒，UI 非零字节/速率事件 {} 次，实际备源探测完成，坏尝试未留下半包。",
            start.elapsed().as_secs(),
            ticks.load(Ordering::Relaxed)
        );
    }
}
