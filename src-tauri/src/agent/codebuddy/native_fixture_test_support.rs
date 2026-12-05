//! 仅测试使用的 native peer 构建，复用 Cargo 已编译的 Rust 与原生依赖。

use std::path::{Path, PathBuf};

/// 识别 Cargo 旧 deps 布局与新 build/<package>/<hash>/out 布局，仅查询当前 profile。
fn dependency_directories(executable: &Path) -> Vec<PathBuf> {
    let parent = executable.parent().expect("test executable parent");
    let profile = if parent.file_name().is_some_and(|name| name == "deps") {
        parent.parent().expect("Cargo profile directory")
    } else {
        let build = parent
            .ancestors()
            .nth(3)
            .filter(|path| path.file_name().is_some_and(|name| name == "build"))
            .expect("Cargo test executable must be in deps or build/<package>/<hash>/out");
        assert_eq!(parent.file_name().unwrap(), "out");
        build.parent().expect("Cargo profile directory")
    };
    let mut directories = Vec::new();
    let deps = profile.join("deps");
    if deps.is_dir() {
        directories.push(deps);
    }
    let build = profile.join("build");
    if build.is_dir() {
        for package in std::fs::read_dir(build).unwrap() {
            let package = package.unwrap().path();
            if !package.is_dir() {
                continue;
            }
            let old_out = package.join("out");
            if old_out.is_dir() {
                // 旧布局的 build-script 输出包含 SQLite 等原生库。
                directories.push(old_out);
                continue;
            }
            for artifact in std::fs::read_dir(package).unwrap() {
                let out = artifact.unwrap().path().join("out");
                if out.is_dir() {
                    directories.push(out);
                }
            }
        }
    }
    directories.sort();
    directories.dedup();
    directories
}

/// Cargo 1.100 将库文件 hash 移入父目录；两种已确认的 rlib 命名均需识别。
fn built_library(directories: &[PathBuf], name: &str) -> PathBuf {
    let plain = format!("lib{name}.rlib");
    let prefix = format!("lib{name}-");
    directories
        .iter()
        .flat_map(|directory| std::fs::read_dir(directory).unwrap())
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            let filename = path.file_name().unwrap().to_string_lossy();
            filename == plain
                || (filename.starts_with(&prefix)
                    && path
                        .extension()
                        .is_some_and(|extension| extension == "rlib"))
        })
        .max_by_key(|path| (path.metadata().unwrap().modified().unwrap(), path.clone()))
        .unwrap_or_else(|| panic!("built dependency {name} not found in {directories:?}"))
}

/// 用响应文件逐行传参，路径中的空格无需 shell 转义，Windows 也不会超过命令行长度上限。
pub(super) fn build_native_peer(
    directory: &Path,
    fixture: &str,
    dependencies: &[&str],
    binary_name: &str,
) -> PathBuf {
    let directories = dependency_directories(&std::env::current_exe().unwrap());
    let binary = directory.join(binary_name);
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(format!("{fixture}.rs"));
    let mut arguments = vec![
        "--edition=2024".to_owned(),
        "--crate-name".to_owned(),
        fixture.to_owned(),
        source.to_str().expect("UTF-8 fixture path").to_owned(),
    ];
    // all 同时提供直接/传递 Rust 依赖和 build-script 产出的原生链接库。
    for path in &directories {
        arguments.push(format!(
            "-Lall={}",
            path.to_str().expect("UTF-8 Cargo path")
        ));
    }
    for name in dependencies {
        let library = built_library(&directories, name);
        arguments.push("--extern".to_owned());
        arguments.push(format!(
            "{name}={}",
            library.to_str().expect("UTF-8 dependency path")
        ));
    }
    arguments.push("-o".to_owned());
    arguments.push(binary.to_str().expect("UTF-8 peer path").to_owned());
    let response = directory.join("native-peer.rsp");
    std::fs::write(&response, arguments.join("\n")).unwrap();
    let mut command = std::process::Command::new("rustc");
    command.arg(format!(
        "@{}",
        response.to_str().expect("UTF-8 response path")
    ));
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    // 编译后代可能仍持有继承句柄；写入文件，只等待 rustc 退出，不再等待输出 pipe 的 EOF。
    let stderr = directory.join("native-peer.stderr");
    command
        .stdin(std::process::Stdio::null())
        .stdout(std::fs::File::create(directory.join("native-peer.stdout")).unwrap())
        .stderr(std::fs::File::create(&stderr).unwrap());
    let status = command.status().unwrap();
    assert!(
        status.success(),
        "{}",
        String::from_utf8_lossy(&std::fs::read(stderr).unwrap())
    );
    binary
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 旧 deps 中的 hash 库和 build-script 原生目录都应保留。
    #[test]
    fn legacy_layout_keeps_rust_and_native_search_directories() {
        let root = tempfile::tempdir().unwrap();
        let profile = root.path().join("debug with spaces");
        let deps = profile.join("deps");
        let native = profile.join("build/libsqlite3-sys-oldhash/out");
        std::fs::create_dir_all(&deps).unwrap();
        std::fs::create_dir_all(&native).unwrap();
        let library = deps.join("libserde_json-oldhash.rlib");
        std::fs::write(&library, "fixture").unwrap();
        let directories = dependency_directories(&deps.join("test-host"));
        assert_eq!(built_library(&directories, "serde_json"), library);
        assert!(directories.contains(&native));
    }

    /// 新目录中的直接依赖、传递依赖与原生库不能只扫描测试 exe 的 out。
    #[test]
    fn cargo_1100_layout_resolves_unhashed_libraries_across_packages() {
        let root = tempfile::tempdir().unwrap();
        let profile = root.path().join("debug with spaces");
        let host = profile.join("build/serena-desktop/hosthash/out");
        let json = profile.join("build/serde_json/jsonhash/out");
        let serde = profile.join("build/serde/serdehash/out");
        let sqlite = profile.join("build/libsqlite3-sys/sqlitehash/out");
        for path in [&host, &json, &serde, &sqlite] {
            std::fs::create_dir_all(path).unwrap();
        }
        let library = json.join("libserde_json.rlib");
        std::fs::write(&library, "fixture").unwrap();
        let directories = dependency_directories(&host.join("test-host"));
        assert_eq!(built_library(&directories, "serde_json"), library);
        assert!(directories.contains(&serde));
        assert!(directories.contains(&sqlite));
        assert!(directories.contains(&host));
    }

    /// 实际编译带空格的响应文件和输出路径，确认 rustc 按行而不是按空格拆参。
    #[test]
    fn response_file_builds_native_peer_with_space_paths() {
        let root = tempfile::tempdir().unwrap();
        let directory = root.path().join("native peer with spaces");
        std::fs::create_dir(&directory).unwrap();
        let binary = build_native_peer(
            &directory,
            "codebuddy_execute_child",
            &["rusqlite", "serde_json"],
            "peer with spaces.exe",
        );
        assert!(binary.is_file());
        assert!(directory.join("native-peer.rsp").is_file());
    }

    /// 改用文件收集输出后，编译失败仍须包含 rustc 的实际错误路径，不能只报告退出码。
    #[test]
    #[should_panic(expected = "missing_native_fixture.rs")]
    fn failed_compile_preserves_stderr_diagnostic() {
        let directory = tempfile::tempdir().unwrap();
        build_native_peer(
            directory.path(),
            "missing_native_fixture",
            &[],
            "missing-peer.exe",
        );
    }
}
