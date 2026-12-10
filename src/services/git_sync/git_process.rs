//! Bounded Git subprocess execution and cancellation.
#![deny(clippy::unwrap_used, clippy::expect_used)]
use super::*;
use std::process::Stdio;
use tokio::process::Command;

/// Run `git <args>`, optionally in `cwd` (else the process's current dir).
///
/// stdout is captured and returned; stderr is captured only for error messages.
/// A non-zero exit or a [`GIT_COMMAND_TIMEOUT`] overrun maps to
/// [`AppError::internal`] with credential-scrubbed stderr. Interactive credential
/// prompts are disabled (`GIT_TERMINAL_PROMPT=0`) so a misconfigured private repo
/// fails fast instead of hanging the worker.
pub(super) async fn run_git_opt_cwd(cwd: Option<&Path>, args: &[&str]) -> AppResult<String> {
    staged::check_cancelled()?;
    let cancellation = staged::CANCEL.try_with(Clone::clone).unwrap_or_default();
    #[cfg(test)]
    let test_config = testing::CONFIG.try_with(Clone::clone).unwrap_or_default();
    let mut cmd = Command::new("git");
    #[cfg(test)]
    cmd.args(&test_config.git_args);
    #[cfg(test)]
    if let Some(config) = &test_config.global_config {
        cmd.env("GIT_CONFIG_GLOBAL", config);
    }
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    cmd.args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        // A repository-controlled .lfsconfig must not create a second network
        // request outside the pinned smart-HTTP transport.
        .env("GIT_LFS_SKIP_SMUDGE", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        // The supervisor kills and reaps before releasing the checkout fence.
        // Kill-on-drop also protects unexpected unwinding/runtime shutdown.
        .kill_on_drop(true);

    #[cfg(unix)]
    cmd.process_group(0);
    if let Ok(fd) = staged::WRITER_FD.try_with(|fd| *fd) {
        // SAFETY: this owned workspace descriptor stays open across spawn. Only
        // the child clears CLOEXEC, so crash cleanup can detect surviving writers.
        unsafe {
            cmd.pre_exec(move || {
                if libc::fcntl(fd, libc::F_SETFD, 0) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
    }

    let child = cmd.spawn().map_err(|e| {
        AppError::internal(format!(
            "git {}: failed to run (is git installed?): {e}",
            bounded_diagnostic(&args.join(" "), args)
        ))
    })?;
    let mut process_group = GitProcessGroupGuard::new(child.id());
    let monitored_root = monitored_git_workspace(cwd, args);
    let output = child.wait_with_output();
    tokio::pin!(output);
    #[cfg(test)]
    let command_timeout = test_config.timeout.unwrap_or(GIT_COMMAND_TIMEOUT);
    #[cfg(not(test))]
    let command_timeout = GIT_COMMAND_TIMEOUT;
    let deadline = tokio::time::sleep(command_timeout);
    tokio::pin!(deadline);
    let mut quota_tick = tokio::time::interval(Duration::from_millis(500));
    quota_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

    let output = loop {
        tokio::select! {
            output = &mut output => {
                let output = output.map_err(|e| AppError::internal(format!(
                    "git {}: failed to run (is git installed?): {e}",
                    bounded_diagnostic(&args.join(" "), args)
                )))?;
                // `wait_with_output` observed complete process exit. Only now
                // may the cancellation guard stop owning the process group.
                process_group.kill();
                process_group.disarm();
                break output;
            }
            _ = &mut deadline => {
                process_group.kill();
                let _ = (&mut output).await;
                process_group.disarm();
                return Err(AppError::internal(format!(
                    "git {} timed out after {}s",
                    bounded_diagnostic(&args.join(" "), args),
                    GIT_COMMAND_TIMEOUT.as_secs()
                )));
            }
            _ = cancellation.cancelled() => {
                process_group.kill();
                let _ = (&mut output).await;
                process_group.disarm();
                return Err(AppError::unavailable("repository Git operation cancelled"));
            }
            _ = quota_tick.tick(), if monitored_root.is_some() => {
                let Some(root) = monitored_root.as_deref() else { continue; };
                if tokio::fs::try_exists(root).await.unwrap_or(false) {
                    let check = async {
                        validate_checkout_tree(root).await?;
                        if staged::WRITER_FD.try_with(|_| ()).is_ok() {
                            staged::workspace::require_space(staged::workspace::free_bytes(root)?, 0, 0)?;
                        }
                        Ok::<_, AppError>(())
                    }.await;
                    if let Err(error) = check {
                        process_group.kill();
                        let _ = (&mut output).await;
                        process_group.disarm();
                        return Err(error);
                    }
                }
            }
        }
    };

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let code = output
            .status
            .code()
            .map(|c| c.to_string())
            .unwrap_or_else(|| "signal".to_string());
        return Err(AppError::internal(format!(
            "git {} exited {}: {}",
            bounded_diagnostic(&args.join(" "), args),
            code,
            bounded_diagnostic(stderr.trim(), args)
        )));
    }

    Ok(String::from_utf8_lossy(&output.stdout).to_string())
}

fn bounded_diagnostic(value: &str, args: &[&str]) -> String {
    let mut scrubbed = sanitize(value);
    for arg in args {
        if let Some((_, credential)) = arg.split_once("x-access-token:") {
            if let Some((credential, _)) = credential.split_once('@') {
                if !credential.is_empty() {
                    scrubbed = scrubbed.replace(credential, "***");
                    if let Ok(decoded) =
                        percent_encoding::percent_decode_str(credential).decode_utf8()
                    {
                        if !decoded.is_empty() {
                            scrubbed = scrubbed.replace(decoded.as_ref(), "***");
                        }
                    }
                }
            }
        }
    }
    scrubbed.chars().take(2048).collect()
}

#[cfg(test)]
#[test]
fn diagnostics_redact_credentials_even_without_url_context_and_bound_output() {
    let auth = "url.https://x-access-token:PRIVATE_TEST_TOKEN@example.com/repo.insteadOf=https://example.com/repo";
    let diagnostic = bounded_diagnostic(
        &format!("PRIVATE_TEST_TOKEN {auth} {}", "x".repeat(4096)),
        &["-c", auth],
    );
    assert!(!diagnostic.contains("PRIVATE_TEST_TOKEN"));
    assert_eq!(diagnostic.chars().count(), 2048);
    let encoded = "https://x-access-token:PRIVATE%2FTEST@example.com/repo";
    assert!(!bounded_diagnostic("PRIVATE/TEST", &[encoded]).contains("PRIVATE/TEST"));
}

pub(super) fn monitored_git_workspace(cwd: Option<&Path>, mut args: &[&str]) -> Option<PathBuf> {
    // Network policy prepends `-c key=value` pairs before the subcommand.
    // Account for them so hardened clone/fetch calls still enforce disk budgets.
    while args.len() >= 2 && args[0] == "-c" {
        args = &args[2..];
    }
    match args.first().copied() {
        Some("clone") => args.last().map(PathBuf::from),
        Some("fetch" | "reset" | "checkout") => cwd.map(Path::to_path_buf),
        _ => None,
    }
}

/// Killing only the direct `git` process can leave credential helpers, hooks,
/// or transport children writing after cancellation. Every invocation owns a
/// fresh process group and this guard terminates the complete tree whenever the
/// command future is dropped or reaches its deadline.
struct GitProcessGroupGuard {
    #[cfg(unix)]
    process_group: Option<i32>,
}

impl GitProcessGroupGuard {
    fn kill(&self) {
        #[cfg(unix)]
        if let Some(process_group) = self.process_group {
            // SAFETY: only the process group created for this Git invocation.
            unsafe {
                libc::kill(-process_group, libc::SIGKILL);
            }
        }
    }
    fn new(pid: Option<u32>) -> Self {
        Self {
            #[cfg(unix)]
            process_group: pid.and_then(|pid| i32::try_from(pid).ok()),
        }
    }

    fn disarm(&mut self) {
        #[cfg(unix)]
        {
            self.process_group = None;
        }
    }
}

impl Drop for GitProcessGroupGuard {
    fn drop(&mut self) {
        #[cfg(unix)]
        if let Some(process_group) = self.process_group.take() {
            // SAFETY: the child was created in a fresh process group whose ID
            // equals its PID; negative kill targets only that owned group.
            unsafe {
                libc::kill(-process_group, libc::SIGKILL);
            }
        }
    }
}
