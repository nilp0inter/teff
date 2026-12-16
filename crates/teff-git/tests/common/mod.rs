use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use teff_git::Git;

static NEXT_ID: AtomicU64 = AtomicU64::new(0);

pub fn generate_ssh_key(private_key: &Path) -> PathBuf {
    let status = Command::new("ssh-keygen")
        .arg("-q")
        .arg("-t")
        .arg("ed25519")
        .arg("-N")
        .arg("")
        .arg("-f")
        .arg(private_key)
        .arg("-C")
        .arg("teff-test")
        .status()
        .expect("ssh-keygen is required for isolated SSH signing tests");
    assert!(status.success(), "ssh-keygen failed");
    private_key.with_extension("pub")
}

pub struct TempDir {
    path: PathBuf,
}

impl TempDir {
    pub fn new(label: &str) -> Self {
        let base = std::env::temp_dir();
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock is before epoch")
            .as_nanos();
        for _ in 0..100 {
            let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
            let path = base.join(format!(
                "teff-git-{label}-{}-{nanos}-{id}",
                std::process::id()
            ));
            match fs::create_dir(&path) {
                Ok(()) => return Self { path },
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => panic!("failed to create test temp dir {}: {error}", path.display()),
            }
        }
        panic!("failed to allocate a unique test temp dir");
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

pub struct TestContext {
    pub temp: TempDir,
    env: Vec<(OsString, OsString)>,
    pub signing_public_key: PathBuf,
    pub allowed_signers: PathBuf,
}

impl TestContext {
    pub fn new(label: &str) -> Self {
        let temp = TempDir::new(label);
        let global_config = temp.path().join("global.gitconfig");
        let system_config = temp.path().join("system.gitconfig");
        fs::write(&global_config, "").expect("write empty global config");
        fs::write(&system_config, "").expect("write empty system config");
        let home = temp.path().join("home");
        let xdg = home.join("xdg");
        fs::create_dir_all(&xdg).expect("create isolated home");

        let public_key = generate_ssh_key(&temp.path().join("id_ed25519"));

        let public_key_text = fs::read_to_string(&public_key).expect("read generated public key");
        let allowed_signers = temp.path().join("allowed_signers");
        fs::write(
            &allowed_signers,
            format!("teff@example.com {}\n", public_key_text.trim()),
        )
        .expect("write allowed signers");

        let env = vec![
            (OsString::from("HOME"), home.into_os_string()),
            (OsString::from("XDG_CONFIG_HOME"), xdg.into_os_string()),
            (
                OsString::from("GIT_CONFIG_GLOBAL"),
                global_config.into_os_string(),
            ),
            (
                OsString::from("GIT_CONFIG_SYSTEM"),
                system_config.into_os_string(),
            ),
            (OsString::from("GIT_CONFIG_NOSYSTEM"), OsString::from("1")),
            (OsString::from("GIT_TERMINAL_PROMPT"), OsString::from("0")),
        ];

        Self {
            temp,
            env,
            signing_public_key: public_key,
            allowed_signers,
        }
    }

    pub fn git_env(&self) -> Vec<(OsString, OsString)> {
        self.env.clone()
    }

    pub fn open(&self, path: &Path) -> Git {
        Git::open_with_env(path, self.git_env()).expect("open Git adapter")
    }

    fn configure_command(&self, command: &mut Command) {
        command
            .envs(self.env.iter().map(|(key, value)| (key, value)))
            .stdin(Stdio::null());
    }

    pub fn git(&self, cwd: &Path, args: &[&str]) -> Output {
        let mut command = Command::new("git");
        command.current_dir(cwd).args(args);
        self.configure_command(&mut command);
        command.output().expect("run git")
    }

    pub fn git_ok(&self, cwd: &Path, args: &[&str]) -> String {
        let output = self.git(cwd, args);
        assert!(
            output.status.success(),
            "git {:?} failed in {}:\nstdout: {}\nstderr: {}",
            args,
            cwd.display(),
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    pub fn configure_signing(&self, repo: &Path) {
        self.git_ok(repo, &["config", "--local", "user.name", "Teff Test"]);
        self.git_ok(
            repo,
            &["config", "--local", "user.email", "teff@example.com"],
        );
        self.git_ok(repo, &["config", "--local", "gpg.format", "ssh"]);
        self.git_ok(
            repo,
            &[
                "config",
                "--local",
                "user.signingKey",
                self.signing_public_key.to_str().expect("UTF-8 key path"),
            ],
        );
        self.git_ok(
            repo,
            &[
                "config",
                "--local",
                "gpg.ssh.allowedSignersFile",
                self.allowed_signers.to_str().expect("UTF-8 signers path"),
            ],
        );
        // Adapter commits/merges must sign explicitly through `-S`.
        self.git_ok(repo, &["config", "--local", "commit.gpgSign", "false"]);
    }

    pub fn init_repo(&self, name: &str) -> PathBuf {
        let path = self.temp.path().join(name);
        fs::create_dir_all(&path).expect("create repo dir");
        self.git_ok(&path, &["init", "-q", "-b", "main"]);
        self.configure_signing(&path);
        path
    }

    pub fn create_bare_remote(&self, name: &str) -> PathBuf {
        let path = self.temp.path().join(name);
        self.git_ok(
            self.temp.path(),
            &["init", "-q", "--bare", "-b", "main", name],
        );
        path
    }

    pub fn clone_repo(&self, remote: &Path, name: &str) -> PathBuf {
        let destination = self.temp.path().join(name);
        self.git_ok(
            self.temp.path(),
            &[
                "clone",
                "-q",
                remote.to_str().expect("UTF-8 remote path"),
                destination.to_str().expect("UTF-8 clone path"),
            ],
        );
        self.configure_signing(&destination);
        destination
    }

    pub fn add_remote(&self, repo: &Path, remote_name: &str, remote_path: &Path) {
        self.git_ok(
            repo,
            &[
                "remote",
                "add",
                remote_name,
                remote_path.to_str().expect("UTF-8 remote path"),
            ],
        );
    }

    pub fn write(&self, repo: &Path, relative: &str, bytes: &[u8]) {
        let path = repo.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create parent dirs");
        }
        fs::write(path, bytes).expect("write test file");
    }

    pub fn commit_paths(&self, repo: &Path, paths: &[&str], message: &str, signed: bool) -> String {
        let mut add_args = vec!["add", "--"];
        add_args.extend_from_slice(paths);
        self.git_ok(repo, &add_args);
        let mut commit_args = vec!["commit"];
        if signed {
            commit_args.push("-S");
        }
        commit_args.extend_from_slice(&["-m", message]);
        self.git_ok(repo, &commit_args);
        self.rev_parse(repo, "HEAD")
    }

    pub fn rev_parse(&self, repo: &Path, revision: &str) -> String {
        self.git_ok(repo, &["rev-parse", "--verify", revision])
            .trim()
            .to_owned()
    }

    pub fn parents(&self, repo: &Path, revision: &str) -> Vec<String> {
        let line = self.git_ok(repo, &["rev-list", "--parents", "-n", "1", revision]);
        line.split_whitespace().skip(1).map(str::to_owned).collect()
    }
}
