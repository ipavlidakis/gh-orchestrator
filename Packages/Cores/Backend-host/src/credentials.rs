use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

const OUTPUT_LIMIT: usize = 16 * 1024;

/// A GitHub access token. It stays in memory and has no `Debug`, `Display` or serialization.
pub struct Token(String);

impl Token {
    /// Accepts the same characters and length as the Swift host.
    pub fn new(value: String) -> Option<Self> {
        let valid = (8..=1024).contains(&value.len())
            && value
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"_.-".contains(&byte));
        valid.then_some(Self(value))
    }

    pub(crate) fn authorization(&self) -> String {
        format!("Bearer {}", self.0)
    }
}

/// Why `gh` gave no token. It carries no output from `gh`, which can contain the token.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CliFailure {
    Missing,
    LoggedOut,
    Outdated,
    TimedOut,
    Unusable,
    Cancelled,
}

pub trait Credentials: Send + Sync {
    /// Blocks until the token is available. `cancel` can turn true at any time.
    fn token(&self, cancel: &AtomicBool) -> Result<Token, CliFailure>;
}

/// The github.com token of the user's GitHub CLI login. It changes no `gh` state.
pub struct GitHubCli {
    pub executables: Vec<PathBuf>,
    pub timeout: Duration,
}

impl GitHubCli {
    /// GUI apps do not always inherit the shell `PATH`, so this looks in the install locations
    /// first. Linux and Windows then look in `PATH`, for Nix, Scoop, Chocolatey or `~/.local/bin`.
    pub fn installed() -> Self {
        #[allow(unused_mut)]
        let mut executables = install_locations();
        #[cfg(not(target_os = "macos"))]
        if let Some(path) = std::env::var_os("PATH") {
            executables.extend(gh_platform::path_locations(&path, PROGRAM));
        }
        Self {
            executables,
            timeout: Duration::from_secs(10),
        }
    }
}

#[cfg(target_os = "macos")]
fn install_locations() -> Vec<PathBuf> {
    ["/opt/homebrew/bin/gh", "/usr/local/bin/gh"]
        .map(PathBuf::from)
        .into()
}

#[cfg(all(unix, not(target_os = "macos")))]
fn install_locations() -> Vec<PathBuf> {
    [
        "/usr/bin/gh",
        "/usr/local/bin/gh",
        "/home/linuxbrew/.linuxbrew/bin/gh",
        "/snap/bin/gh",
    ]
    .map(PathBuf::from)
    .into()
}

#[cfg(windows)]
fn install_locations() -> Vec<PathBuf> {
    [
        ("ProgramFiles", r"GitHub CLI\gh.exe"),
        ("LOCALAPPDATA", r"Microsoft\WinGet\Links\gh.exe"),
    ]
    .into_iter()
    .filter_map(|(root, rest)| Some(PathBuf::from(std::env::var_os(root)?).join(rest)))
    .collect()
}

/// The full name keeps a `gh.cmd` or `gh.bat` out on Windows.
#[cfg(any(not(target_os = "macos"), test))]
const PROGRAM: &str = if cfg!(windows) { "gh.exe" } else { "gh" };

fn is_executable(path: &Path) -> bool {
    let Ok(metadata) = path.metadata() else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        metadata.is_file() && metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    metadata.is_file()
}

/// A fixed environment keeps `GH_TOKEN`, `GITHUB_TOKEN` and debug settings away from `gh`.
fn command(executable: &Path) -> Command {
    let mut command = Command::new(executable);
    command
        .args(["auth", "token", "--hostname", "github.com"])
        .env_clear();
    #[cfg(unix)]
    let (inherited, directory) = (
        // The last three let `gh` find its configuration and the Linux keyring.
        [
            "HOME",
            "USER",
            "LOGNAME",
            "TMPDIR",
            "XDG_CONFIG_HOME",
            "XDG_RUNTIME_DIR",
            "DBUS_SESSION_BUS_ADDRESS",
        ],
        PathBuf::from("/"),
    );
    #[cfg(windows)]
    let (inherited, directory) = (
        [
            "USERPROFILE",
            "USERNAME",
            "APPDATA",
            "LOCALAPPDATA",
            "SystemRoot",
            "TEMP",
            "TMP",
        ],
        PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\".into())),
    );
    for name in inherited {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
    }
    #[cfg(unix)]
    command.env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin");
    command
        .envs([
            ("GH_DEBUG", ""),
            ("GH_PROMPT_DISABLED", "1"),
            ("GH_NO_UPDATE_NOTIFIER", "1"),
            ("NO_COLOR", "1"),
        ])
        .current_dir(directory)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    // A GUI process has no console, so Windows would open one for each call.
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000);
    command
}

type Pipe = (bool, Option<Vec<u8>>);

/// Kills and reaps `gh` on every way out. Both are no-ops after it has exited and been waited for.
struct Reaped(Child);

impl Drop for Reaped {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Drains one pipe on its own thread, so neither pipe can fill up and block `gh`.
/// A process that `gh` started can keep the pipe open after `gh` ends. The thread then lasts as
/// long as that process. Nothing waits for it.
fn drain(errors: bool, pipe: impl Read + Send + 'static, done: mpsc::Sender<Pipe>) {
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let read = pipe.take(OUTPUT_LIMIT as u64 + 1).read_to_end(&mut bytes);
        let bytes = (read.is_ok() && bytes.len() <= OUTPUT_LIMIT).then_some(bytes);
        let _ = done.send((errors, bytes));
    });
}

impl Credentials for GitHubCli {
    fn token(&self, cancel: &AtomicBool) -> Result<Token, CliFailure> {
        let executable = self
            .executables
            .iter()
            .find(|path| is_executable(path))
            .ok_or(CliFailure::Missing)?;
        let deadline = Instant::now() + self.timeout;
        let spawned = command(executable).spawn();
        let mut gh = Reaped(spawned.map_err(|_| CliFailure::Unusable)?);
        let child = &mut gh.0;
        let (done, pipes) = mpsc::channel();
        drain(
            false,
            child.stdout.take().ok_or(CliFailure::Unusable)?,
            done.clone(),
        );
        drain(true, child.stderr.take().ok_or(CliFailure::Unusable)?, done);
        let (mut output, mut errors, mut status) = (None, None, None);
        let result = loop {
            if cancel.load(Ordering::Acquire) {
                break Err(CliFailure::Cancelled);
            }
            if Instant::now() >= deadline {
                break Err(CliFailure::TimedOut);
            }
            match pipes.recv_timeout(Duration::from_millis(10)) {
                Ok((_, None)) => break Err(CliFailure::Unusable),
                Ok((false, bytes)) => output = bytes,
                Ok((true, bytes)) => errors = bytes,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                // Both pipes are closed. Wait for the exit without spinning.
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    std::thread::sleep(Duration::from_millis(5))
                }
            }
            if status.is_none() {
                status = child.try_wait().map_err(|_| CliFailure::Unusable)?;
            }
            if let (Some(status), Some(_), Some(_)) = (status, &output, &errors) {
                break Ok(status.success());
            }
        };
        let succeeded = result?;
        if !succeeded {
            let message = String::from_utf8_lossy(&errors.unwrap_or_default()).into_owned();
            // `gh auth token` arrived in 2.17.0. Older versions reject its flag or name.
            if message.contains("unknown flag") || message.contains("unknown command") {
                return Err(CliFailure::Outdated);
            }
            return Err(if message.contains("no oauth token") {
                CliFailure::LoggedOut
            } else {
                CliFailure::Unusable
            });
        }
        let mut token =
            String::from_utf8(output.unwrap_or_default()).map_err(|_| CliFailure::Unusable)?;
        if token.ends_with('\n') {
            token.pop();
        }
        if cfg!(windows) && token.ends_with('\r') {
            token.pop();
        }
        Token::new(token).ok_or(CliFailure::Unusable)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A `gh` that the test builds, in a `PATH` folder that only the test uses.
    #[test]
    fn a_gh_from_path_is_found_and_gives_its_token() {
        let folder = std::env::temp_dir().join(format!("gho-gh-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let source = folder.join("gh.rs");
        std::fs::write(
            &source,
            r#"fn main() {
                let arguments: Vec<_> = std::env::args().skip(1).collect();
                assert_eq!(arguments, ["auth", "token", "--hostname", "github.com"]);
                assert!(std::env::var_os("GH_TOKEN").is_none());
                println!("synthetic-token-123");
            }"#,
        )
        .unwrap();
        let built = Command::new("rustc")
            .arg("-o")
            .arg(folder.join(PROGRAM))
            .arg(&source)
            .status()
            .unwrap();
        assert!(built.success());
        let path = std::env::join_paths([&folder]).unwrap();
        let gh = GitHubCli {
            executables: gh_platform::path_locations(&path, PROGRAM),
            // A first run can wait for a virus scanner.
            timeout: Duration::from_secs(60),
        };
        let token = gh.token(&AtomicBool::new(false));
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(
            token.map(|token| token.authorization()),
            Ok("Bearer synthetic-token-123".to_string())
        );
    }
}
