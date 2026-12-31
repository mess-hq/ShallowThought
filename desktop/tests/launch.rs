//! Check the executable before a fixture supplies any graphical environment.

#[cfg(target_os = "linux")]
#[test]
fn no_display_exits_before_opening_the_home() {
    use std::{
        process::{Command, Stdio},
        time::{Duration, Instant},
    };

    let lab = tempfile::tempdir().unwrap();
    let home = lab.path().join("state");
    let mut child = Command::new(env!("CARGO_BIN_EXE_shallowthought-desktop"))
        .env_clear()
        .env("HOME", lab.path())
        .env("THO_HOME", &home)
        .current_dir(lab.path())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);

    while child.try_wait().unwrap().is_none() {
        if Instant::now() >= deadline {
            let _ = child.kill();
            child.wait().unwrap();
            panic!("desktop did not exit without a display");
        }

        std::thread::sleep(Duration::from_millis(20));
    }

    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8_lossy(&output.stderr).contains("Wayland or X11"));
    assert!(!home.exists());
}
