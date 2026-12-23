use super::*;

#[test]
fn mask_union_never_joins_across_an_accident() {
    let excluded = union(vec![(4., 6.), (2., 5.), (9., 10.)]);
    assert_eq!(eligible(12., &excluded), [(0., 2.), (6., 9.), (10., 12.)]);
}

#[test]
fn partial_windows_weight_samples_and_preserve_negative_video() {
    let mut t = json!({"planned":3,"windows":[
        {"start":0,"end":10,"samples":160000,"raw":5.},
        {"start":10,"end":12,"samples":32000,"raw":8.},
        {"start":20,"end":24,"raw":null,"reason":"failure"}]});
    aggregate(&mut t, false);
    assert_eq!(t["raw"], 5.5);
    assert_eq!(t["status"], "partial");
    assert_eq!(t["coveredSeconds"], 12.);
    t["windows"] = json!([{"start":0,"end":3,"raw":-1.},{"start":2,"end":5,"raw":0.}]);
    aggregate(&mut t, true);
    assert_eq!(t["raw"], -0.5);
    assert_eq!(t["coveredSeconds"], 5.);
}

#[test]
fn consent_and_corrupt_file_never_replace_the_previous_graph() {
    let folder = crate::alpha::Scratch::new(&std::env::temp_dir(), "quality-unit").unwrap();
    let base = &folder.0;
    let job = Job::new();
    assert!(audio::Predictor::new(&job, base, base)
        .path
        .unwrap_err()
        .contains("未确认"));
    assert!(audio::install(&job, base, base, "import", None).is_err());
    audio::install(&job, base, base, "accept", None).unwrap();
    assert!(audio::Predictor::new(&job, base, base)
        .path
        .unwrap_err()
        .contains("未安装"));
    let old = base.join("audiobox-pq/fp32-v1/pq.onnx");
    fs::create_dir_all(old.parent().unwrap()).unwrap();
    fs::write(&old, b"old").unwrap();
    let bad = base.join("bad");
    fs::write(&bad, b"bad").unwrap();
    assert!(audio::install(
        &job,
        base,
        base,
        "import",
        Some(bad.to_string_lossy().into())
    )
    .is_err());
    assert_eq!(fs::read(&old).unwrap(), b"old");
    assert!(audio::install(&job, base, base, "verify", None).is_err());
    audio::install(&job, base, base, "revoke", None).unwrap();
    assert_eq!(audio::status(base, base)["accepted"], false);
}

#[test]
fn external_result_requires_technical_protocol_and_exact_pts() {
    let mut t = json!({});
    let asset = "f".repeat(64);
    let pts: Vec<_> = (0..64).map(|i| i as f64 / 25.).collect();
    let mut packet = json!({"protocol":"dover++-technical-rgb7x7-32x2-fp32-v1","revision":video::SOURCE,"sha256":video::WEIGHT,
        "asset":asset,"stream":0,"seed":42,"backend":"test","tool":"fixture","elapsed_ms":1,
        "segments":[{"first":0,"pts":pts.iter().step_by(2).collect::<Vec<_>>(),"raw":-0.2,
        "xy":(0..49).map(|i|[i%7*32,i/7*32]).collect::<Vec<_>>()}]});
    let check = |p: &Value, t: &mut Value| {
        video::score(
            &serde_json::to_vec(p).unwrap(),
            &asset,
            &json!({"width":224,"height":224,"index":0}),
            &pts,
            2.56,
            &[(0., 2.56)],
            t,
        )
    };
    check(&packet, &mut t).unwrap();
    assert_eq!(t["windows"][0]["raw"], -0.2);
    packet["segments"][0]["pts"][1] = json!(0.09);
    assert!(check(&packet, &mut t).is_err());
    packet["protocol"] = json!("DOVER");
    assert!(check(&packet, &mut t).is_err());
}

#[test]
fn cancel_before_probe() {
    let job = Job::new();
    job.cancel();
    assert!(fingerprint(&job, Path::new(file!())).is_err());
    assert!(diagnostics::run(
        &job,
        &mut std::process::Command::new("unused"),
        1,
        0,
        |_| {}
    )
    .unwrap_err()
    .contains("取消"));
}

#[test]
#[ignore = "requires local FFmpeg 9, optional offline graphs and synthetic fixture"]
fn synthetic_scan() -> Result<()> {
    let lab = PathBuf::from(std::env::var_os("QUALITY_LAB").unwrap());
    let file = lab.join("test.mkv");
    let job = Job::new();
    let runtime = runtime_info(&job)?;
    let root = lab.join("test-models");
    let full = std::env::var_os("QUALITY_REAL").is_some();
    let base = lab.join(if full { "real-state" } else { "no-model-state" });
    fs::create_dir_all(&base).map_err(msg)?;
    if full {
        audio::install(&job, &root, &base, "accept", None)?;
        audio::install(
            &job,
            &root,
            &base,
            "import",
            Some(lab.join("pq-fp32-v1.onnx").to_string_lossy().into()),
        )?;
        fs::write(base.join("dover-nc-v1"), video::SOURCE).map_err(msg)?;
        video::import(&base, lab.join("tech.json").to_str().unwrap())?;
    }
    let mut scan = Scan {
        base: &base,
        job: &job,
        model: audio::Predictor::new(&job, &root, &base),
        runtime,
    };
    let path = file.to_str().unwrap();
    let result = scan.file(path, None, true, |_, _| {})?;
    println!("{}", result["summary"]);
    println!("{}", result["reportPath"]);
    let tracks = &result["tracks"];
    assert_eq!(result["verdict"], "review");
    assert!(tracks[1]["metrics"]["lufs"].is_number());
    assert!(tracks[0]["metrics"]["blur"]["mean"].is_number());
    assert_eq!(tracks[0]["events"][0]["start"], 4.);
    assert_eq!(tracks[1]["events"][0]["start"], 2.);
    assert_eq!(tracks[1]["raw"].is_number(), full);
    assert_eq!(tracks[0]["raw"].is_number(), full);
    if full {
        assert_eq!(scan.file(path, None, false, |_, _| {})?["cached"], true);
        assert_eq!(tracks[1]["windows"][1]["samples"], 32000);
        assert!((tracks[0]["raw"].as_f64().unwrap() + 0.1398785).abs() < 0.0001);
        assert!((tracks[1]["raw"].as_f64().unwrap() - 7.08592).abs() < 0.001);
        assert_eq!(tracks[0]["cambi"][1]["frame"], 96);
        let two = lab.join("two.mka");
        let other = scan.file(two.to_str().unwrap(), None, true, |_, _| {})?;
        assert!(other["tracks"][0]["raw"].is_number());
        assert!(other["tracks"][1]["raw"].is_null());
        assert_eq!(other["tracks"][2]["status"], "not_applicable");
    } else {
        let review = json!({"asset":result["asset"],"ids":[tracks[1]["events"][0]["id"]]});
        let revised = scan.file(path, Some(&review), false, |_, _| {})?;
        assert_ne!(result["cacheKey"], revised["cacheKey"]);
        // The sine crosses zero at the edge of the injected silence.
        assert!(
            (revised["tracks"][1]["eligibleSeconds"].as_f64().unwrap() - 11.).abs() < 2. / 48000.
        );
        assert_eq!(revised["tracks"][0]["eligibleSeconds"], 12.);
        fs::remove_file(base.join(format!("{}.review.json", result["asset"].as_str().unwrap())))
            .map_err(msg)?;
    }
    Ok(())
}

#[test]
fn quality_catalog_matches_pinned_artifacts() {
    let catalog: Value =
        serde_json::from_str(include_str!("../../../quality-models.json")).unwrap();
    let models = catalog["models"].as_array().unwrap();
    let pq = models.iter().find(|m| m["id"] == "audiobox-pq").unwrap();
    assert_eq!(pq["artifact"]["sha256"], audio::GRAPH);
    assert_eq!(pq["artifact"]["bytes"], 387602601);
    assert_eq!(pq["delivery"], "managed-download");
    assert_eq!(pq["managerRedistribution"], true);
    let release =
        "https://github.com/AngleNaris/shadowsreleases/releases/download/model-audiobox-pq-fp32-v1";
    assert_eq!(pq["artifact"]["url"], format!("{release}/pq-fp32-v1.onnx"));
    assert_eq!(
        pq["notice"]["url"],
        format!("{release}/pq-fp32-v1.NOTICE.txt")
    );
    let notice = include_bytes!("../../../../docs/modules/quality-notices.txt");
    assert_eq!(pq["notice"]["bytes"], notice.len());
    assert_eq!(pq["notice"]["sha256"], sha(notice));
    let video = models
        .iter()
        .find(|m| m["id"] == "dover-plus-plus-technical")
        .unwrap();
    assert_eq!(video["artifact"]["sha256"], video::WEIGHT);
    assert_eq!(video["export"], Value::Null);
    assert_eq!(video["managerRedistribution"], false);
}

#[test]
#[ignore = "isolated comparison, synthetic inputs only, requires explicit license acceptance"]
fn comparison_sample() -> Result<()> {
    let Some(sample) = std::env::var_os("QUALITY_SAMPLE") else {
        return Ok(());
    };
    let file = PathBuf::from(sample);
    let scratch = crate::alpha::Scratch::new(file.parent().unwrap(), "quality-bench")?;
    let base = &scratch.0;
    let job = Job::new();
    assert_eq!(
        std::env::var("QUALITY_BENCH_CONSENT").as_deref(),
        Ok("cc-by-4.0+noncommercial")
    );
    if file.extension().unwrap() == "mkv" {
        fs::write(base.join("dover-nc-v1"), video::SOURCE).map_err(msg)?;
        video::import(base, file.with_extension("tech.json").to_str().unwrap())?;
    } else {
        assert_eq!(audio::status(base, base)["managed"], true);
        assert!(audio::install(&job, base, base, "remove", None).is_err());
        assert!(audio::Predictor::new(&job, base, base)
            .path
            .unwrap_err()
            .contains("未确认"));
        audio::install(&job, base, base, "accept", None)?;
    }
    let mut scan = Scan {
        base,
        job: &job,
        model: audio::Predictor::new(&job, base, base),
        runtime: runtime_info(&job)?,
    };
    let result = scan.file(file.to_str().unwrap(), None, true, |_, _| {})?;
    if file.extension().unwrap() == "m4a" {
        let track = &result["tracks"][0];
        assert_eq!(track["windows"][0]["samples"], 160000);
        if track["duration"] == 12.0 {
            assert_eq!(track["windows"][1]["samples"], 32000);
        }
    }
    fs::copy(
        result["reportPath"].as_str().unwrap(),
        file.with_extension("report.json"),
    )
    .map_err(msg)?;
    println!("{}", result["summary"]);
    Ok(())
}
