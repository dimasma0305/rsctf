use std::path::{Path, PathBuf};

use rsctf::services::git_sync::{validate_repository, RepositoryValidationReport};
use rsctf::utils::scoring::{
    DEFAULT_CHALLENGE_SUBMISSION_LIMIT, DEFAULT_JEOPARDY_DIFFICULTY,
    DEFAULT_JEOPARDY_MIN_SCORE_RATE,
};

const SUCCESS: i32 = 0;
const VALIDATION_FAILED: i32 = 1;
const USAGE_ERROR: i32 = 2;

#[derive(Debug, Eq, PartialEq)]
struct CheckOptions {
    root: PathBuf,
    github: bool,
    deny_warnings: bool,
}

enum ChallengeCommand {
    Help,
    Version,
    Check(CheckOptions),
    Matrix(PathBuf),
    PatchPreview(PathBuf, PathBuf),
    PatchCheck(String),
    PatchContext(PathBuf, String),
    PatchPolicy(i32, String, Vec<String>),
    PatchJobSource(uuid::Uuid, uuid::Uuid),
}

fn usage() -> &'static str {
    "Usage:\n\
       rsctf challenge check [--github] [--deny-warnings] [REPOSITORY]\n\
       rsctf challenge matrix [REPOSITORY]\n\
       rsctf challenge patch-preview CURRENT.zip CANDIDATE.zip\n\
       rsctf challenge patch-check PINNED_IMAGE\n\
       rsctf challenge patch-policy CHALLENGE EDITABLE_DIRECTORY [PROTECTED_FILE ...]\n\
       rsctf challenge patch-context REVISION.zip EXPECTED_TREE > context.tar\n\
     \n\
     Validates .gzevent and challenge.yaml files without importing or executing them.\n\
     matrix           Print a dynamic GitHub container-build matrix as JSON\n\
     patch-preview    Compare file contents and executable bits in two build ZIPs\n\
     patch-check      Test a local starter and the isolated builder with a disposable COPY build\n\
     patch-context    Write a build context verified against a saved Git tree\n\
     --github         Emit GitHub Actions workflow annotations\n\
     --deny-warnings  Return failure when warnings are present\n\
     -h, --help       Show this help\n\
     -V, --version    Show the rsctf version"
}

fn parse_matrix_options<I>(arguments: I) -> Result<ChallengeCommand, String>
where
    I: Iterator<Item = String>,
{
    let mut root = None;
    for argument in arguments {
        match argument.as_str() {
            "-h" | "--help" => return Ok(ChallengeCommand::Help),
            "-V" | "--version" => return Ok(ChallengeCommand::Version),
            value if value.starts_with('-') => {
                return Err(format!("unknown option {value:?}\n\n{}", usage()));
            }
            value if root.is_none() => root = Some(PathBuf::from(value)),
            value => return Err(format!("unexpected argument {value:?}\n\n{}", usage())),
        }
    }
    Ok(ChallengeCommand::Matrix(
        root.unwrap_or_else(|| PathBuf::from(".")),
    ))
}

fn parse_check_options<I>(arguments: I) -> Result<ChallengeCommand, String>
where
    I: Iterator<Item = String>,
{
    let mut github = false;
    let mut deny_warnings = false;
    let mut root = None;
    for argument in arguments {
        match argument.as_str() {
            "--github" => github = true,
            "--deny-warnings" => deny_warnings = true,
            "-h" | "--help" => return Ok(ChallengeCommand::Help),
            "-V" | "--version" => return Ok(ChallengeCommand::Version),
            value if value.starts_with('-') => {
                return Err(format!("unknown option {value:?}\n\n{}", usage()));
            }
            value if root.is_none() => root = Some(PathBuf::from(value)),
            value => return Err(format!("unexpected argument {value:?}\n\n{}", usage())),
        }
    }
    Ok(ChallengeCommand::Check(CheckOptions {
        root: root.unwrap_or_else(|| PathBuf::from(".")),
        github,
        deny_warnings,
    }))
}

fn parse_command<I>(mut arguments: I) -> Result<ChallengeCommand, String>
where
    I: Iterator<Item = String>,
{
    match arguments.next().as_deref() {
        Some("check") => parse_check_options(arguments),
        Some("matrix") => parse_matrix_options(arguments),
        Some("patch-check") => match (arguments.next(), arguments.next()) {
            (Some(flag), None) if flag == "--help" || flag == "-h" => Ok(ChallengeCommand::Help),
            (Some(image), None) if !image.starts_with('-') => {
                Ok(ChallengeCommand::PatchCheck(image))
            }
            _ => Err(format!("expected one pinned image\n\n{}", usage())),
        },
        Some("patch-policy") => {
            let id = arguments
                .next()
                .and_then(|id| id.parse::<i32>().ok())
                .filter(|id| *id > 0)
                .ok_or("expected challenge ID")?;
            let directory = arguments.next().ok_or("expected editable directory")?;
            Ok(ChallengeCommand::PatchPolicy(
                id,
                directory,
                arguments.collect(),
            ))
        }
        Some("patch-job-source") => match (arguments.next(), arguments.next(), arguments.next()) {
            (Some(a), Some(c), None) => Ok(ChallengeCommand::PatchJobSource(
                a.parse().map_err(|_| "invalid attempt UUID")?,
                c.parse().map_err(|_| "invalid claim UUID")?,
            )),
            _ => Err("expected build attempt and claim UUIDs".into()),
        },
        Some("patch-context") => match (arguments.next(), arguments.next(), arguments.next()) {
            (Some(flag), None, None) if flag == "--help" || flag == "-h" => {
                Ok(ChallengeCommand::Help)
            }
            (Some(path), Some(tree), None) => Ok(ChallengeCommand::PatchContext(path.into(), tree)),
            _ => Err(format!(
                "expected REVISION.zip and EXPECTED_TREE\n\n{}",
                usage()
            )),
        },
        Some("patch-preview") => match (arguments.next(), arguments.next(), arguments.next()) {
            (Some(flag), None, None) if flag == "--help" || flag == "-h" => {
                Ok(ChallengeCommand::Help)
            }
            (Some(current), Some(candidate), None) => Ok(ChallengeCommand::PatchPreview(
                current.into(),
                candidate.into(),
            )),
            _ => Err(format!(
                "expected CURRENT.zip and CANDIDATE.zip\n\n{}",
                usage()
            )),
        },
        Some("-h" | "--help") => Ok(ChallengeCommand::Help),
        Some(command) => Err(format!(
            "unknown challenge command {command:?}\n\n{}",
            usage()
        )),
        None => Err(format!("missing challenge command\n\n{}", usage())),
    }
}

fn repository_report(root: &Path) -> Result<RepositoryValidationReport, i32> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| {
            eprintln!("failed to initialize the validation runtime: {error}");
            USAGE_ERROR
        })?;
    Ok(runtime.block_on(validate_repository(root)))
}

fn github_escape_data(value: &str) -> String {
    value
        .replace('%', "%25")
        .replace('\r', "%0D")
        .replace('\n', "%0A")
}

fn github_escape_property(value: &str) -> String {
    github_escape_data(value)
        .replace(':', "%3A")
        .replace(',', "%2C")
}

fn render(report: &RepositoryValidationReport, root: &Path, github: bool) {
    for diagnostic in &report.diagnostics {
        let path = diagnostic.path.to_string_lossy();
        if github {
            println!(
                "::{} file={}::{}",
                diagnostic.level.as_str(),
                github_escape_property(&path),
                github_escape_data(&diagnostic.message)
            );
        } else {
            println!(
                "{}: {}: {}",
                if path.is_empty() {
                    root.display().to_string()
                } else {
                    path.into_owned()
                },
                diagnostic.level.as_str(),
                diagnostic.message
            );
        }
    }
    println!(
        "checked {} event(s) and {} challenge(s): {} error(s), {} warning(s)",
        report.event_count,
        report.challenge_count,
        report.error_count(),
        report.warning_count()
    );
    if report.is_valid() {
        println!(
            "rsctf defaults: minScoreRate={}, difficulty={}, submissionLimit={}",
            DEFAULT_JEOPARDY_MIN_SCORE_RATE,
            DEFAULT_JEOPARDY_DIFFICULTY,
            DEFAULT_CHALLENGE_SUBMISSION_LIMIT
        );
    }
}

fn run_check(options: CheckOptions) -> i32 {
    let report = match repository_report(&options.root) {
        Ok(report) => report,
        Err(status) => return status,
    };
    render(&report, &options.root, options.github);
    if report.is_valid() && !(options.deny_warnings && report.warning_count() > 0) {
        SUCCESS
    } else {
        VALIDATION_FAILED
    }
}

fn run_matrix(root: PathBuf) -> i32 {
    let report = match repository_report(&root) {
        Ok(report) => report,
        Err(status) => return status,
    };
    if !report.is_valid() {
        render(&report, &root, false);
        return VALIDATION_FAILED;
    }
    match serde_json::to_string(&serde_json::json!({
        "include": report.container_builds,
    })) {
        Ok(matrix) => {
            println!("{matrix}");
            SUCCESS
        }
        Err(error) => {
            eprintln!("failed to serialize the container matrix: {error}");
            USAGE_ERROR
        }
    }
}

pub fn run<I>(arguments: I) -> i32
where
    I: Iterator<Item = String>,
{
    match parse_command(arguments) {
        Ok(ChallengeCommand::Help) => {
            println!("{}", usage());
            SUCCESS
        }
        Ok(ChallengeCommand::Version) => {
            println!("rsctf {}", env!("CARGO_PKG_VERSION"));
            SUCCESS
        }
        Ok(ChallengeCommand::Check(options)) => run_check(options),
        Ok(ChallengeCommand::Matrix(root)) => run_matrix(root),
        Ok(ChallengeCommand::PatchCheck(image)) => patch_status(
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(anyhow::Error::from)
                .and_then(|rt| rt.block_on(rsctf::services::ad::patches::check_builder(image)))
                .map(|()| {
                    println!("Starter verified. Isolated build and local image import passed.")
                }),
        ),
        Ok(ChallengeCommand::PatchPolicy(id, directory, protected)) => {
            patch_status(super::patch_preview::policy(id, directory, protected))
        }
        Ok(ChallengeCommand::PatchJobSource(attempt, claim)) => {
            patch_status(super::patch_preview::job_source(attempt, claim))
        }
        Ok(ChallengeCommand::PatchContext(path, tree)) => {
            patch_status(super::patch_preview::context(&path, &tree))
        }
        Ok(ChallengeCommand::PatchPreview(current, candidate)) => {
            patch_status(super::patch_preview::run(&current, &candidate))
        }
        Err(error) => {
            eprintln!("{error}");
            USAGE_ERROR
        }
    }
}

fn patch_status(result: anyhow::Result<()>) -> i32 {
    match result {
        Ok(()) => SUCCESS,
        Err(error) => {
            eprintln!("{error:#}");
            VALIDATION_FAILED
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(arguments: &[&str]) -> Result<ChallengeCommand, String> {
        parse_command(arguments.iter().map(|argument| (*argument).to_string()))
    }

    #[test]
    fn patch_check_requires_one_image() {
        assert!(parse(&["patch-check"]).is_err());
        assert!(parse(&["patch-check", "one", "two"]).is_err());
        assert!(matches!(
            parse(&["patch-check", "one"]),
            Ok(ChallengeCommand::PatchCheck(_))
        ));
    }

    #[test]
    fn check_options_are_bounded_and_order_independent() {
        let ChallengeCommand::Check(options) =
            parse(&["check", "--deny-warnings", "fixtures", "--github"]).unwrap()
        else {
            panic!("expected check command");
        };
        assert_eq!(
            options,
            CheckOptions {
                root: PathBuf::from("fixtures"),
                github: true,
                deny_warnings: true,
            }
        );
        assert!(parse(&["check", "one", "two"]).is_err());
        assert!(parse(&["check", "--unknown"]).is_err());
    }

    #[test]
    fn challenge_namespace_rejects_unknown_or_missing_commands() {
        assert!(parse(&[]).is_err());
        assert!(parse(&["unknown"]).is_err());
    }

    #[test]
    fn matrix_accepts_at_most_one_repository_path() {
        let ChallengeCommand::Matrix(root) = parse(&["matrix", "fixtures"]).unwrap() else {
            panic!("expected matrix command");
        };
        assert_eq!(root, PathBuf::from("fixtures"));
        assert!(parse(&["matrix", "one", "two"]).is_err());
        assert!(parse(&["matrix", "--unknown"]).is_err());
    }

    #[test]
    fn github_escaping_covers_commands_and_properties() {
        assert_eq!(github_escape_data("a%\nb\r"), "a%25%0Ab%0D");
        assert_eq!(github_escape_property("a:b,c"), "a%3Ab%2Cc");
    }
}
