//! Test process tree only. Normal Windows descendant creation inherits Job membership.
use std::{
    os::windows::process::CommandExt,
    process::{Command, Stdio},
    time::Duration,
};

/// 先写完整 PID 再原子发布，避免观察进程读到刚创建的空文件或部分数字。
fn publish_pid(directory: &std::path::Path, name: &str) {
    let pending = directory.join(format!("{name}.pending"));
    std::fs::write(&pending, std::process::id().to_string()).unwrap();
    std::fs::rename(pending, directory.join(name)).unwrap();
}

fn main() {
    let args: Vec<_> = std::env::args_os().collect();
    let directory = std::path::PathBuf::from(&args[1]);
    let mode = args[2].to_str().unwrap();
    if mode == "leaf" {
        publish_pid(&directory, "leaf.pid");
    } else {
        let _child = Command::new(std::env::current_exe().unwrap())
            .arg(&directory)
            .arg("leaf")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(0x08000000)
            .spawn()
            .unwrap();
        while !directory.join("leaf.pid").exists() {
            std::thread::sleep(Duration::from_millis(1));
        }
        publish_pid(&directory, "main.pid");
        if mode == "main-exit" {
            return;
        }
    }
    loop {
        std::thread::sleep(Duration::from_secs(1));
    }
}
