const PARA2: &str = "Fresh02 juniper zorblax02 quintivo fendral sparkos lintel vexmar pluntexorb";
    let dir = std::env::temp_dir().join(format!(
        "delu-typing-replay-{}-{}",
        name,
        std::process::id()
    ));
        assert!(
            on_disk(&dir).contains(PARA2),
            "older writer overwrote newer text"
        );
        assert!(stripped.contains(PARA2), "split-marks save lost characters");