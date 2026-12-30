use super::*;
fn fixture(name: &str) -> (PathBuf, PathBuf, PathBuf) {
    let root = Path::new(crate::ROOT).join(format!("test-{}-{name}", std::process::id()));
    let base = root.join("Documents/configs");
    let dir = root.join("backups");
    fs::create_dir_all(&base).unwrap();
    fs::create_dir(&dir).unwrap();
    for (name, contents) in NAMES.iter().zip([
        r#"{"resolution":[800,600],"keys":{"other":1234567890123456789012}}"#,
        r#"{"frame":4,"other":"keep"}"#,
        r#"{"tiaozi_size":1,"yingguang_sen":0,"illum_auto_switch":1,"keys":[2]}"#,
    ]) {
        write_new(&base.join(name), contents.as_bytes()).unwrap()
    }
    (root, base, dir)
}
fn act(r: &Path, d: &Path, q: V) -> R<V> {
    execute(r, d, &q, None, || Ok(Native::default()))
}
#[test]
fn matrix() -> R<()> {
    let (r, b, d) = fixture("matrix");
    let old = snapshot(&mut files(&b, 3)?)?;
    for enabled in [false, true] {
        for (p, w, h, f) in [
            ("超极致画质", 2560, 1440, if enabled { 10 } else { 4 }),
            ("2K 120", 2560, 1440, 4),
            ("1080p 120", 1920, 1080, 4),
            ("1080p 60", 1920, 1080, 2),
            ("900p 120", 1600, 900, 4),
            ("900p 60", 1600, 900, 2),
            ("720p 60", 1280, 720, 2),
            ("540p 60", 960, 540, 2),
            ("540p 25", 960, 540, if enabled { 11 } else { 0 }),
        ] {
            execute(&r, &d, &json!({"op":"apply","preset":p}), None, || {
                Ok(Native {
                    enabled,
                    idle: enabled,
                    prototype: false,
                })
            })?;
            let new = snapshot(&mut files(&b, 3)?)?;
            assert_eq!(parse(&new[0])?["resolution"], json!([w, h]));
            assert!(std::str::from_utf8(&new[0])?.contains("1234567890123456789012"));
            assert_eq!(parse(&new[1])?["frame"], f);
            assert_eq!(parse(&new[1])?["other"], "keep");
            assert_eq!(parse(&new[2])?["keys"], json!([2]));
            if !matches!(p, "超极致画质" | "540p 25") {
                assert_eq!(old[2], new[2])
            }
            act(&r, &d, json!({"op":"restore"}))?;
            assert_eq!(snapshot(&mut files(&b, 3)?)?, old);
        }
    }
    act(&r, &d, json!({"op":"archive"}))?;
    assert_eq!(list(&d, "done")?.len(), 4);
    act(&r, &d, json!({"op":"scale","value":1.5}))?;
    assert_eq!(parse(&fs::read(b.join("optconfig"))?)?["tiaozi_size"], 1.5);
    act(&r, &d, json!({"op":"factory"}))?;
    assert_eq!(
        parse(&fs::read(b.join("pcconfig"))?)?["resolution"],
        json!([2560, 1440])
    );
    assert_eq!(
        preset(
            "900p 120",
            9,
            Native {
                enabled: true,
                ..Native::default()
            }
        )?
        .2,
        9
    );
    Ok(())
}
#[test]
fn safe_failure() -> R<()> {
    let (r, b, d) = fixture("rollback");
    let old = snapshot(&mut files(&b, 3)?)?;
    assert!(native(&json!({"ok":true,"state":"partial"})).is_err());
    assert!(native(&json!({"ok":true,"state":"native","updatePending":true})).is_err());
    assert!(merge(br#"{"a":0,"a":2}"#, json!({})).is_err());
    assert!(act(&r, &d, json!({"op":"apply","preset":"invalid"})).is_err());
    assert!(executable(&r, false, true).is_err());
    let q = json!({"op":"apply","preset":"720p 60"});
    let locked = files(&b, 2)?;
    assert!(act(&r, &d, q.clone()).is_err());
    drop(locked);
    fs::write(r.join("lifeafter.exe"), b"invalid")?;
    assert!(
        execute(&r, &d, &q, Some(executable(&r, false, false)?), || Ok(
            Native::default()
        ))
        .is_err()
    );
    assert_eq!(snapshot(&mut files(&b, 3)?)?, old);
    act(&r, &d, q.clone())?;
    let j = list(&d, "done")?.pop().unwrap();
    let pending = j.with_extension("pending");
    fs::rename(&j, &pending)?;
    fs::write(b.join("pcconfig"), &old[0])?;
    act(&r, &d, json!({"op":"archive"}))?;
    assert_eq!(snapshot(&mut files(&b, 3)?)?, old);
    fs::rename(pending.with_extension("rolledback"), &pending)?;
    fs::write(b.join("qualityconfig"), b"external")?;
    assert!(act(&r, &d, q).is_err());
    assert_eq!(fs::read(b.join("qualityconfig"))?, b"external");
    Ok(())
}
#[test]
fn launches() -> R<()> {
    let (r, b, d) = fixture("launch");
    fs::create_dir_all(r.join("Documents/bin/x64-3"))?;
    let mut ids = vec![];
    for (path, p, fever, perf) in [
        ("lifeafter.exe", "2K 120", false, false),
        ("mingrizhihou.exe", "900p 60", true, false),
        ("Documents/bin/x64-3/lifeafter.exe", "540p 25", true, true),
    ] {
        fs::copy(Path::new(crate::ROOT).join("stub.exe"), r.join(path))?;
        let result = execute(
            &r,
            &d,
            &json!({"op":"apply","preset":p}),
            Some(executable(&r, fever, perf)?),
            || Ok(Native::default()),
        )?;
        let id = result["pid"].as_u64().unwrap();
        let file = r.join(format!("{id}.started"));
        for _ in 0..150 {
            if file.exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10))
        }
        assert_eq!(fs::read(file)?, fs::read(b.join("pcconfig"))?);
        ids.push(id)
    }
    for id in ids {
        assert!(!r.join(format!("{id}.ended")).exists())
    }
    Ok(())
}
#[test]
fn compatibility_read_only() -> R<()> {
    let path = Path::new(crate::ROOT).join("bench-data/settings.json");
    if !path.exists() {
        return Ok(());
    }
    let s = parse(&fs::read(path)?)?;
    for game in s["roots"].as_array().unwrap() {
        let r = Path::new(game.as_str().unwrap());
        let start = Instant::now();
        let v = status(r)?;
        let n = native(&v)?;
        println!(
            "read only {:?} {} idle={} {}ms",
            r,
            v["state"],
            n.idle,
            start.elapsed().as_millis()
        );
        let input = NAMES
            .iter()
            .map(|name| fs::read(r.join("Documents/configs").join(name)))
            .collect::<Result<Vec<_>, _>>()?;
        for p in ["超极致画质", "540p 25", "900p 120"] {
            let _ = desired(&input, p, n)?;
        }
    }
    Ok(())
}
#[test]
fn speed() -> R<()> {
    let (r, base, d) = fixture("speed");
    let mut report = String::from("iteration,newMs\n");
    for i in 1..=11 {
        let old = snapshot(&mut files(&base, 3)?)?;
        let clock = Instant::now();
        act(&r, &d, json!({"op":"apply","preset":"900p 60"}))?;
        let rust = clock.elapsed().as_secs_f64() * 1000.;
        assert_eq!(
            parse(&fs::read(base.join("pcconfig"))?)?["resolution"],
            json!([1600, 900])
        );
        act(&r, &d, json!({"op":"restore"}))?;
        assert_eq!(snapshot(&mut files(&base, 3)?)?, old);
        report.push_str(&format!("{i},{rust:.3}\n"))
    }
    fs::write(Path::new(crate::ROOT).join("write.csv"), report)?;
    Ok(())
}
#[test]
fn restore_extra_frame() -> R<()> {
    let (r, b, d) = fixture("high-frame");
    fs::write(b.join("qualityconfig"), br#"{"frame":10}"#)?;
    act(&r, &d, json!({"op":"apply","preset":"720p 60"}))?;
    assert!(act(&r, &d, json!({"op":"restore"})).is_err());
    assert_eq!(parse(&fs::read(b.join("qualityconfig"))?)?["frame"], 2);
    execute(&r, &d, &json!({"op":"restore"}), None, || {
        Ok(Native {
            enabled: true,
            ..Native::default()
        })
    })?;
    assert_eq!(parse(&fs::read(b.join("qualityconfig"))?)?["frame"], 10);
    Ok(())
}

#[test]
fn migration08_coherent_v4_restore_and_sandbox() -> R<()> {
    let (r,b,d)=fixture("legacy-restore");
    let old=b.join("profile_backups");fs::create_dir(&old)?;
    let stamp="20261229-110000";
    let a=br#"{"resolution":[1280,720],"v4":true}"#;
    let q=br#"{"frame":2,"v4":true}"#;
    for (k,s) in [("pcconfig",a.as_slice()),("qualityconfig",q.as_slice())] {
        fs::write(old.join(format!("{k}.{stamp}.bak")),s)?;
    }
    let before=fs::read(b.join("pcconfig"))?;
    act(&r,&d,json!({"op":"restore"}))?;
    assert_eq!(fs::read(b.join("pcconfig"))?,a);assert_eq!(fs::read(b.join("qualityconfig"))?,q);
    assert_eq!(fs::read(old.join(format!("pcconfig.{stamp}.bak")))?,a);
    act(&r,&d,json!({"op":"restore"}))?;assert_eq!(fs::read(b.join("pcconfig"))?,before);
    fs::write(old.join("pcconfig.20261229-120000.bak"),a)?;
    assert!(backup4::restore(&r,None).is_err()); // no mixing across timestamps
    Ok(())
}
#[test]
fn migration08_owned_cleanup_only() -> R<()> {
    let (r,_b,d)=fixture("owned-clean");
    for i in 0..6 {act(&r,&d,json!({"op":"apply","preset":if i%2==0{"720p 60"}else{"1080p 60"}}))?;}
    let all=list(&d,"done")?;let first=all[0].clone();
    let foreign=all[1].join("private.txt");fs::write(&foreign,b"leave-me")?;
    assert!(act(&r,&d,json!({"op":"clean"})).is_err()); assert_eq!(list(&d,"done")?.len(),6);
    fs::remove_file(&foreign)?;
    act(&r,&d,json!({"op":"archive"}))?;assert_eq!(list(&d,"archive")?.len(),2);
    let result=act(&r,&d,json!({"op":"clean"}))?;assert_eq!(result["removed"],5);assert!(first.is_dir());assert!(list(&d,"archive")?.is_empty());
    Ok(())
}


#[test]
fn native_consent_is_routed() -> R<()> {
    // The unrelated native game-internal FPS consent API remains routed.
    assert_eq!(super::super::hub::checked("getFpsConsent",&json!([]),"")?["ok"],true);
    Ok(())
}


#[test] fn review14_intermediate_and_fallback()->R<()> {
 let (r,b,d)=fixture("additional");
 for p in ["2K 120","1080p 120","900p 120"]{for frame in 7..=10 {
 fs::write(b.join("qualityconfig"),format!(r#"{{"frame":{frame},"other":123}}"#))?;
 execute(&r,&d,&json!({"op":"apply","preset":p}),None,||Ok(Native{enabled:true,..Default::default()}))?;
 assert_eq!(parse(&fs::read(b.join("qualityconfig"))?)?["frame"],frame);
 }}
 println!("12 retained extra-frame cases matched");
 fs::write(b.join("qualityconfig"),r#"{"frame":4}"#)?;
 let res=execute(&r,&d,&json!({"op":"apply","preset":"1080p 60"}),Some(r.join("inert-not-present.exe")),||Err("optional fps package unavailable".into()));
 assert!(res.is_err());assert!(!res.unwrap_err().to_string().contains("optional fps package unavailable"));
 assert!(list(&d,"done")?.len()==12);
 fs::write(b.join("qualityconfig"),r#"{"frame":11}"#)?;
 assert!(execute(&r,&d,&json!({"op":"apply","preset":"1080p 60"}),Some(r.join("missing.exe")),||Err("missing".into())).is_err());
 fs::write(r.join("Documents/update.ini.tmp"),"")?;
 assert!(!optional_missing(&r)?);
 Ok(())
}
#[test] fn review14_profile_pending_upgrade_gate()->R<()> {
 let (r,_,_)=fixture("pending");let base=r.join("data/v5");let d=base.join("profiles/aaaaaaaaaaaaaaaa");fs::create_dir_all(&d)?;
 act(&r,&d,json!({"op":"apply","preset":"1080p 60"}))?;
 let done=list(&d,"done")?.pop().unwrap();fs::rename(&done,done.with_extension("pending"))?;
 assert!(crate::hub::review14_inspect(&base).is_err(),"preflight accepted a .pending profile transaction"); Ok(())
}
