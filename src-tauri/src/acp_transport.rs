//! Command construction for generic ACP local/SSH stdio. No ACP-specific agent
//! flags or authentication/configuration changes are ever added here.
use crate::{
    acp_discovery,
    model::{AcpLaunch, Host},
    runner,
};
use std::{
    collections::HashSet,
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

pub const REMOTE_READY_METHOD: &str = "_monitter/acp_transport_ready";
pub const REMOTE_SUPERVISOR: &str = include_str!("acp_remote.py");

pub fn command(host: &Host, launch: &AcpLaunch, cwd: &str) -> Result<Command, String> {
    if !crate::model::valid_acp_launch(launch) || cwd.contains('\0') || cwd.is_empty() {
        return Err("Invalid ACP executable, arguments or working folder.".into());
    }
    let mut command = match host.kind.as_str() {
        "local" => local_command(launch, cwd, std::env::var_os("PATH").as_deref())?,
        "ssh" => {
            let target = runner::ssh_target(host)?;
            if target.starts_with('-') || target.chars().any(char::is_control) {
                return Err("Invalid SSH target for ACP.".into());
            }
            let mut command = runner::ssh_command(host);
            runner::add_ssh_options(&mut command, host);
            let mut remote = vec![
                "python3".into(),
                "-u".into(),
                "-c".into(),
                REMOTE_SUPERVISOR.into(),
                cwd.into(),
                launch.command.clone(),
            ];
            remote.extend(launch.args.iter().cloned());
            command.arg("-T").arg("--").arg(target).arg(
                remote
                    .iter()
                    .map(|arg| runner::posix_quote(arg))
                    .collect::<Vec<_>>()
                    .join(" "),
            );
            command
        }
        _ => return Err("Unknown host kind for ACP.".into()),
    };
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    runner::isolate_child(&mut command);
    Ok(command)
}

fn local_command(
    launch: &AcpLaunch,
    cwd: &str,
    inherited_path: Option<&OsStr>,
) -> Result<Command, String> {
    if launch.command == "monitter-agy-acp" && !launch.args.is_empty() {
        return Err("Monitter's AGY bridge does not accept custom launch arguments.".into());
    }
    let executable = acp_discovery::resolve_command(&launch.command)?;
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let mut command = local_executable_command(
        &executable,
        &launch.args,
        cwd,
        home.as_deref(),
        inherited_path,
    )?;
    if acp_discovery::is_managed_agy_bridge(launch) {
        let agy = runner::resolve_local_provider("agy", "")?;
        command.arg("--agy").arg(agy);
    }
    Ok(command)
}

fn local_executable_command(
    executable: &Path,
    args: &[String],
    cwd: &str,
    home: Option<&Path>,
    inherited_path: Option<&OsStr>,
) -> Result<Command, String> {
    let mut command = Command::new(executable);
    command.args(args).current_dir(cwd).env(
        "PATH",
        local_runtime_path(executable, cwd, home, inherited_path)?,
    );
    Ok(command)
}

/// Finder normally supplies only `/usr/bin:/bin`. ACP bridge launchers can be
/// `env node` shims, so their child PATH needs the resolved launcher directory
/// and reviewed local runtime directories. This remains an argv invocation;
/// neither a shell nor any provider configuration is involved.
fn local_runtime_path(
    executable: &Path,
    cwd: &str,
    home: Option<&Path>,
    inherited_path: Option<&OsStr>,
) -> Result<OsString, String> {
    #[cfg(not(target_os = "linux"))]
    let _ = cwd;
    let mut paths = Vec::new();
    if let Some(parent) = executable.parent() {
        paths.push(parent.to_path_buf());
    }
    if let Some(home) = home {
        #[cfg(target_os = "linux")]
        paths.extend(mise_mcode_node_bin(executable, Path::new(cwd), home));
        paths.extend([home.join(".local/bin"), home.join(".npm-global/bin")]);
    }
    paths.extend([
        PathBuf::from("/opt/homebrew/bin"),
        PathBuf::from("/usr/local/bin"),
        PathBuf::from("/usr/bin"),
        PathBuf::from("/bin"),
        PathBuf::from("/usr/sbin"),
        PathBuf::from("/sbin"),
    ]);
    if let Some(existing) = inherited_path {
        paths.extend(
            std::env::split_paths(existing)
                .filter(|path| path.is_absolute())
                .take(128),
        );
    }
    let mut seen = HashSet::new();
    paths.retain(|path| seen.insert(path.clone()));
    std::env::join_paths(paths)
        .map_err(|_| "The ACP runtime PATH contains an unsupported directory.".into())
}

/// Aube's installed MCode shim checks its own bin directory, then uses PATH.
/// When there is no sibling Node, use the Node selected by mise's home install
/// only if its ABI matches MCode's compiled addon. A workspace's mise config,
/// shims, and node_modules play no part in this selection.
#[cfg(target_os = "linux")]
fn mise_mcode_node_bin(executable: &Path, cwd: &Path, home: &Path) -> Option<PathBuf> {
    use std::{fs, os::unix::fs::MetadataExt};

    let relative_install = Path::new(".local/share/mise/installs/npm-minimax-ai-code");
    if executable.file_name()? != "mcode" || !executable.starts_with(home.join(relative_install)) {
        return None;
    }
    let home = home.canonicalize().ok()?;
    let installs = home.join(".local/share/mise/installs");
    let workspace = cwd.canonicalize().ok()?;
    if installs.starts_with(&workspace) || workspace.starts_with(&installs) {
        return None;
    }
    let launcher = executable.canonicalize().ok()?;
    let shim_bin = launcher.parent()?;
    let modules = shim_bin.parent()?;
    let package = modules.parent()?;
    let version = package.file_name()?.to_str()?;
    let is_executable = |path: &Path| {
        path.metadata()
            .is_ok_and(|metadata| metadata.is_file() && metadata.mode() & 0o111 != 0)
    };
    if package.parent()? != installs.join("npm-minimax-ai-code")
        || launcher != package.join("node_modules/.bin/mcode")
        || is_executable(&shim_bin.join("node"))
    {
        return None;
    }

    let owner = home.metadata().ok()?.uid();
    let trusted = |path: &Path| {
        path.starts_with(&home)
            && path
                .ancestors()
                .take_while(|part| part.starts_with(&home))
                .all(|part| {
                    fs::symlink_metadata(part).is_ok_and(|metadata| {
                        metadata.uid() == owner
                            && metadata.mode() & 0o022 == 0
                            && !metadata.file_type().is_symlink()
                    })
                })
    };
    let marker =
        format!("#!/bin/sh\n# aube-bin-shim v2 target=../.mise/@minimax-ai+code@{version}/node_modules/@minimax-ai/code/cli.js\n");
    if !trusted(&launcher) || !read_small_file(&launcher, 8 * 1024)?.starts_with(marker.as_bytes())
    {
        return None;
    }
    let addon = modules
        .join(".mise/node_modules/better-sqlite3/build/Release/better_sqlite3.node")
        .canonicalize()
        .ok()?;
    let node_store = installs.join("node");
    let node_install = node_store.join("global").canonicalize().ok()?;
    let node_bin = node_install.join("bin");
    let node = node_bin.join("node");
    let header = node_install.join("include/node/node_version.h");
    if !addon.starts_with(modules.join(".mise"))
        || node_install.parent()? != node_store
        || ![&addon, &node, &header]
            .into_iter()
            .all(|path| trusted(path))
        || !is_executable(&node)
    {
        return None;
    }

    let header = read_small_file(&header, 64 * 1024)?;
    let abi = std::str::from_utf8(&header)
        .ok()?
        .lines()
        .find_map(|line| {
            let value = line.strip_prefix("#define NODE_MODULE_VERSION ")?.trim();
            value.parse::<u32>().ok()
        })?;
    let registration = format!("\0node_register_module_v{abi}\0");
    let addon = read_small_file(&addon, 8 * 1024 * 1024)?;
    (addon.starts_with(b"\x7fELF")
        && addon
            .windows(registration.len())
            .any(|part| part == registration.as_bytes()))
    .then_some(node_bin)
}

#[cfg(target_os = "linux")]
fn read_small_file(path: &Path, limit: usize) -> Option<Vec<u8>> {
    use std::{fs::File, io::Read};

    let metadata = path.metadata().ok()?;
    if !metadata.is_file() || metadata.len() > limit as u64 {
        return None;
    }
    let mut contents = Vec::with_capacity(metadata.len() as usize);
    File::open(path)
        .ok()?
        .take(limit as u64 + 1)
        .read_to_end(&mut contents)
        .ok()?;
    (contents.len() <= limit).then_some(contents)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_launch_quotes_each_argument_and_keeps_ssh_security() {
        let host = Host {
            id: "ssh".into(),
            name: "SSH".into(),
            kind: "ssh".into(),
            address: "fixture-host".into(),
            user: "".into(),
            port: 0,
            identity_file: "".into(),
            default_cwd: "~/work".into(),
            codex_path: "".into(),
            claude_path: "".into(),
            opencode_path: "".into(),
            hermes_path: "".into(),
        };
        let launch = AcpLaunch {
            command: "/path with spaces/agent".into(),
            args: vec!["literal $(not-run)".into(), "quote'arg".into()],
        };
        let built = command(&host, &launch, "~/project folder").unwrap();
        let args = built
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect::<Vec<_>>();
        assert!(args.iter().any(|a| a == "StrictHostKeyChecking=yes"));
        assert!(args.iter().any(|a| a == "BatchMode=yes"));
        assert!(!args.iter().any(|a| a == "-p"));
        let remote = args.last().unwrap();
        assert!(remote.ends_with(
            "'~/project folder' '/path with spaces/agent' 'literal $(not-run)' 'quote'\\''arg'"
        ));
        assert!(!remote.contains("--dangerously"));
        assert!(built
            .get_envs()
            .all(|(key, _)| key != std::ffi::OsStr::new("PATH")));
    }

    #[cfg(unix)]
    #[test]
    fn local_acp_shebang_finds_sibling_runtime_with_minimal_parent_path() {
        use std::{
            fs,
            os::unix::fs::PermissionsExt,
            time::{SystemTime, UNIX_EPOCH},
        };

        let root = std::env::temp_dir().join(format!(
            "monitter-acp-transport-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let bin = root.join("bin");
        fs::create_dir_all(&bin).unwrap();
        let helper = bin.join("agent");
        let runtime = bin.join("fixture-acp-runtime");
        fs::write(&helper, "#!/usr/bin/env fixture-acp-runtime\n").unwrap();
        fs::write(&runtime, "#!/bin/sh\nprintf 'runtime-found\\n'\n").unwrap();
        for script in [&helper, &runtime] {
            fs::set_permissions(script, fs::Permissions::from_mode(0o700)).unwrap();
        }

        let launch = AcpLaunch {
            command: helper.to_string_lossy().into_owned(),
            args: vec![],
        };
        let mut built = local_command(
            &launch,
            root.to_str().unwrap(),
            Some(OsStr::new("/usr/bin:/bin")),
        )
        .unwrap();
        let output = built.output().unwrap();
        let _ = fs::remove_dir_all(&root);

        assert!(output.status.success(), "{:?}", output);
        assert_eq!(output.stdout, b"runtime-found\n");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn mise_mcode_initializes_with_compatible_managed_node() {
        use std::{
            fs,
            io::Write,
            os::unix::fs::{symlink, PermissionsExt},
        };

        let root = std::env::temp_dir().join(format!("monitter-mcode-acp-{}", crate::id()));
        fs::create_dir(&root).unwrap();
        struct Cleanup(PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let _cleanup = Cleanup(root.clone());
        let home = root.join("home");
        let workspace = root.join("workspace");
        fs::create_dir(&workspace).unwrap();
        let installs = home.join(".local/share/mise/installs");
        let package = installs.join("npm-minimax-ai-code");
        let modules = package.join("0.7.10/node_modules");
        let shim_bin = modules.join(".bin");
        let fallback_bin = home.join(".local/bin");
        let node_store = installs.join("node");
        let node_install = node_store.join("26.13.1");
        let header = node_install.join("include/node/node_version.h");
        let aube_store = modules.join(".mise");
        let addon_package = "better-sqlite3@12.11.1/node_modules/better-sqlite3";
        let addon = aube_store
            .join(addon_package)
            .join("build/Release/better_sqlite3.node");
        for dir in [
            &shim_bin,
            &fallback_bin,
            header.parent().unwrap(),
            addon.parent().unwrap(),
            &aube_store.join("node_modules"),
        ] {
            fs::create_dir_all(dir).unwrap();
        }
        symlink("0.7.10", package.join("latest")).unwrap();
        symlink("26.13.1", node_store.join("global")).unwrap();
        symlink(
            format!("../{addon_package}"),
            aube_store.join("node_modules/better-sqlite3"),
        )
        .unwrap();
        fs::write(&addon, b"\x7fELF\0node_register_module_v147\0").unwrap();

        let write_script = |path: &Path, contents: &str| {
            fs::write(path, contents).unwrap();
            fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
        };
        let managed_bin = node_install.join("bin");
        fs::create_dir(&managed_bin).unwrap();
        let fixture_node = r#"#!/bin/sh
test "$2" = acp || exit 3
IFS= read -r frame || exit 4
case "$frame" in
  *'"method":"initialize"'*)
    printf '%s\n' '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1,"agentInfo":{"name":"fixture-node","version":"1"}}}' ;;
  *) exit 5 ;;
esac
"#;
        write_script(&managed_bin.join("node"), fixture_node);
        write_script(
            &fallback_bin.join("node"),
            "#!/bin/sh\nread -r frame\nexit 22\n",
        );
        let launcher = package.join("latest/node_modules/.bin/mcode");
        write_script(
            &launcher,
            r#"#!/bin/sh
# aube-bin-shim v2 target=../.mise/@minimax-ai+code@0.7.10/node_modules/@minimax-ai/code/cli.js
basedir=$(dirname "$0")
entry="$basedir/../.mise/@minimax-ai+code@0.7.10/node_modules/@minimax-ai/code/cli.js"
if [ -x "$basedir/node" ]; then
  exec "$basedir/node" "$entry" "$@"
fi
exec node "$entry" "$@"
"#,
        );

        let initialize = || {
            let mut command = local_executable_command(
                &launcher,
                &["acp".into()],
                workspace.to_str().unwrap(),
                Some(&home),
                Some(OsStr::new("/usr/bin:/bin")),
            )
            .unwrap();
            assert_eq!(command.get_program(), launcher.as_os_str());
            let mut child = command
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            writeln!(
                child.stdin.take().unwrap(),
                "{}",
                serde_json::json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":1,"clientCapabilities":{}}})
            ).unwrap();
            child.wait_with_output().unwrap()
        };

        fs::write(&header, "#define NODE_MODULE_VERSION 127\n").unwrap();
        assert_eq!(initialize().status.code(), Some(22));

        fs::write(&header, "#define NODE_MODULE_VERSION 147\n").unwrap();
        let initialized = initialize();
        assert!(initialized.status.success(), "{initialized:?}");
        let response: serde_json::Value = serde_json::from_slice(&initialized.stdout).unwrap();
        assert_eq!(response["id"], 1);
        assert_eq!(response["result"]["protocolVersion"], 1);
        assert_eq!(response["result"]["agentInfo"]["name"], "fixture-node");

        let sibling = shim_bin.join("node");
        write_script(&sibling, "#!/bin/sh\nread -r frame\nexit 33\n");
        assert_eq!(initialize().status.code(), Some(33));
        fs::remove_file(sibling).unwrap();

        fs::remove_file(managed_bin.join("node")).unwrap();
        let workspace_node = workspace.join("node");
        write_script(&workspace_node, fixture_node);
        symlink(workspace_node, managed_bin.join("node")).unwrap();
        assert_eq!(initialize().status.code(), Some(22));
    }
}
