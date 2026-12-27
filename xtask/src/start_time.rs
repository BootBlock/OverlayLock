//! `cargo xtask start-time`: times real starts of the program on a private desktop, so no overlay
//! reaches the user's screen.
//!
//! It builds the working tree with the `startup-probes` feature and compares it with an earlier
//! probe build, or with itself, which shows the noise of the machine. Each round starts both builds
//! once, in random order. The report gives the median and the 90th percentile of each mark, and the
//! median of the paired differences with a 95 % bootstrap interval. An interval that includes zero
//! proves no change.
//!
//! No test compares a time with a limit: a machine with other work would give false failures.

use std::io::{BufRead, BufReader, PipeReader};
use std::os::windows::io::OwnedHandle;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use crate::cargo::{self, repository_root};
use crate::desktop::{PrivateDesktop, Streams};

/// The rounds that only warm the caches of Windows. They are not counted.
const WARM_UP_ROUNDS: usize = 2;

/// How many rounds count when `--rounds` is absent.
const DEFAULT_ROUNDS: usize = 40;

/// The longest that one start may take. The lock's own `--timeout` ends it soon after.
const START_LIMIT: Duration = Duration::from_secs(15);

/// The exit code of a lock that found another one running.
const ALREADY_LOCKED: u32 = 3;

/// How many resamples give the bootstrap interval.
const RESAMPLES: usize = 4_000;

/// The seed of the random order and of the bootstrap. A fixed seed repeats a report exactly for the
/// same times.
const SEED: u64 = 0x5EED;

const USAGE: &str = "Usage: cargo xtask start-time [--rounds <count>] [--against <exe>] [-- <lock options>]\n       \
  cargo xtask start-time --run <command>\n\n\
  --rounds <count>   how many times to start each build (default: 40)\n\
  --against <exe>    an earlier build with the startup-probes feature to compare with\n                     \
  (default: the working tree itself, which shows the noise)\n\
  -- <lock options>  more options for each lock, for example -- --message Locked\n\
  --run <command>    run one command on a private desktop and return its exit code, for example\n                     \
  --run cargo test --workspace\n\n\
Every lock runs on a private desktop with --timeout 20s.";

/// Runs the `start-time` command with the arguments that follow it, and returns the exit code.
pub fn run(args: impl Iterator<Item = String>) -> Result<u32, String> {
    match parse(args)? {
        Request::Help => {
            println!("{USAGE}");
            Ok(0)
        }
        Request::Run(command) => PrivateDesktop::create()?
            .spawn(&command, Streams::Inherited)?
            .wait(),
        Request::Compare(comparison) => compare(&comparison).map(|()| 0),
    }
}

/// What the command line asks for.
#[derive(Debug, PartialEq)]
enum Request {
    Help,
    /// Run one command on a private desktop.
    Run(Vec<String>),
    Compare(Comparison),
}

/// A comparison of the working tree with another build.
#[derive(Debug, PartialEq)]
struct Comparison {
    rounds: usize,
    against: Option<PathBuf>,
    lock_options: Vec<String>,
}

fn parse(mut args: impl Iterator<Item = String>) -> Result<Request, String> {
    let mut comparison = Comparison {
        rounds: DEFAULT_ROUNDS,
        against: None,
        lock_options: Vec::new(),
    };
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--rounds" => {
                comparison.rounds = args
                    .next()
                    .and_then(|count| count.parse().ok())
                    .filter(|&count| count > 0)
                    .ok_or("--rounds needs a whole number above 0")?;
            }
            "--against" => {
                comparison.against = Some(args.next().ok_or("--against needs a file")?.into());
            }
            "--run" => {
                let command: Vec<String> = args.collect();
                if command.is_empty() {
                    return Err("--run needs a command".to_string());
                }
                return Ok(Request::Run(command));
            }
            "--" => comparison.lock_options.extend(args.by_ref()),
            "-h" | "--help" => return Ok(Request::Help),
            other => return Err(format!("unknown argument '{other}'\n\n{USAGE}")),
        }
    }
    Ok(Request::Compare(comparison))
}

/// Builds the working tree, times both builds and prints the report.
fn compare(comparison: &Comparison) -> Result<(), String> {
    let absolute = |path: &Path| {
        std::path::absolute(path)
            .ok()
            .filter(|path| path.is_file())
            .ok_or_else(|| format!("{} is not a file", path.display()))
    };
    let against = comparison.against.as_deref().map(absolute).transpose()?;
    let tree = cargo::build(&repository_root()?, &["--features", "startup-probes"])?;
    if against.as_ref() == Some(&tree) {
        return Err(format!(
            "{} is the working tree's own build: copy an earlier build to another folder first",
            tree.display()
        ));
    }
    let baseline = against.as_ref().unwrap_or(&tree);
    let desktop = PrivateDesktop::create()?;
    let mut random = Random(SEED);
    let mut rounds = Vec::with_capacity(comparison.rounds);
    for number in 0..comparison.rounds + WARM_UP_ROUNDS {
        let start = |exe: &Path| time_start(&desktop, exe, &comparison.lock_options);
        let round = if random.below(2) == 0 {
            let before = start(baseline)?;
            (before, start(&tree)?)
        } else {
            let after = start(&tree)?;
            (start(baseline)?, after)
        };
        if number >= WARM_UP_ROUNDS {
            rounds.push(round);
        }
    }
    println!("baseline      {}", baseline.display());
    println!("working tree  {}", tree.display());
    println!("options       {}\n", comparison.lock_options.join(" "));
    print!("{}", report(&rounds, &mut random));
    Ok(())
}

/// The marks of one start, in the order they happened, each with the milliseconds since Windows
/// created the process.
#[derive(Debug, PartialEq)]
struct Marks(Vec<(String, f64)>);

impl Marks {
    /// Reads the line that a probe build prints. Returns `None` if it is any other line.
    fn parse(line: &str) -> Option<Self> {
        let marks = line
            .trim_end()
            .strip_prefix("startup ")?
            .split(' ')
            .map(|mark| {
                let (name, at) = mark.split_once('=')?;
                Some((name.to_string(), at.parse().ok()?))
            })
            .collect::<Option<_>>()?;
        Some(Self(marks))
    }

    /// Gets the last time a mark happened: for a mark of each monitor, the last monitor.
    fn last(&self, name: &str) -> Option<f64> {
        let mut marks = self.0.iter().rev();
        marks.find(|(mark, _)| mark == name).map(|&(_, at)| at)
    }
}

/// Starts one lock, waits for its marks and ends it.
fn time_start(desktop: &PrivateDesktop, exe: &Path, options: &[String]) -> Result<Marks, String> {
    let mut command = vec![exe.display().to_string(), "--timeout".into(), "20s".into()];
    if !options
        .iter()
        .any(|option| option.starts_with("--password-hash"))
    {
        command.extend(["-p".to_string(), "go".to_string()]);
    }
    command.extend_from_slice(options);
    let (reader, writer) =
        std::io::pipe().map_err(|error| format!("cannot create a pipe: {error}"))?;
    let output = Streams::Output(OwnedHandle::from(writer).into());
    let process = desktop.spawn(&command, output)?;
    let (sender, receiver) = mpsc::channel();
    // The reader thread ends with the process, which holds the only other end of the pipe.
    let reading = thread::spawn(move || {
        let _ = sender.send(read_marks(reader));
    });
    let marks = match receiver.recv_timeout(START_LIMIT) {
        Ok(Ok(marks)) => Ok(marks),
        // The output ended, so the lock has ended too and its exit code tells why.
        Ok(Err(other)) => Err(no_marks(process.wait()?, &other)),
        Err(_) => Err(format!("no report within {} s", START_LIMIT.as_secs())),
    };
    drop(process);
    let _ = reading.join();
    marks.map_err(|error| format!("{}: {error}", exe.display()))
}

/// Explains a lock that ended without its marks, from its exit code and what it wrote.
fn no_marks(code: u32, output: &str) -> String {
    let cause = match code {
        ALREADY_LOCKED => "another lock is running, so end it and run this again".to_string(),
        0 => "it unlocked before it painted, or it has no startup-probes feature".to_string(),
        code => format!("exit code {code:#x}"),
    };
    format!("the lock ended with no 'startup' line: {cause}. Its output: {output:?}")
}

/// Reads the output of a lock until its marks arrive. Without them, the error is all that it wrote.
fn read_marks(output: PipeReader) -> Result<Marks, String> {
    let mut other = String::new();
    for line in BufReader::new(output).lines() {
        let line = line.unwrap_or_else(|error| format!("cannot read the output: {error}"));
        if let Some(marks) = Marks::parse(&line) {
            return Ok(marks);
        }
        other.push_str(&line);
        other.push('\n');
    }
    Err(other)
}

/// Writes the table: one line for each mark, with the baseline, the working tree and their paired
/// difference. Each round holds the marks of the baseline, then those of the working tree.
fn report(rounds: &[(Marks, Marks)], random: &mut Random) -> String {
    use std::fmt::Write as _;

    let mut names: Vec<&str> = Vec::new();
    for (name, _) in rounds
        .iter()
        .flat_map(|(before, after)| after.0.iter().chain(&before.0))
    {
        if !names.contains(&name.as_str()) {
            names.push(name);
        }
    }
    let mut text = format!(
        "{} starts of each build, in ms since Windows created the process (the last of each mark)\n\n\
         {:<12}{:>19}{:>21}{:>30}\n{:<12}{:>9}{:>10}{:>11}{:>10}{:>30}\n",
        rounds.len(),
        "",
        "baseline",
        "working tree",
        "paired difference",
        "mark",
        "median",
        "p90",
        "median",
        "p90",
        "median [95 % interval]",
    );
    for name in names {
        let column = |marks: Vec<f64>| {
            if marks.is_empty() {
                format!("{:>9}{:>10}", "-", "-")
            } else {
                format!("{:>9.2}{:>10.2}", median(&marks), ninetieth(&marks))
            }
        };
        let before = column(
            rounds
                .iter()
                .filter_map(|round| round.0.last(name))
                .collect(),
        );
        let after = column(
            rounds
                .iter()
                .filter_map(|round| round.1.last(name))
                .collect(),
        );
        let differences = paired_differences(rounds, name);
        let difference = if differences.is_empty() {
            "-".to_string()
        } else {
            let (low, high) = interval(&differences, random);
            format!("{:+.2} [{low:+.2}, {high:+.2}]", median(&differences))
        };
        let _ = writeln!(text, "{name:<12}{before}  {after}{difference:>30}");
    }
    text
}

/// Gets how much later each start of the working tree reached a mark than the start of the baseline
/// in the same round. A round in which one build lacks the mark does not count.
fn paired_differences(rounds: &[(Marks, Marks)], name: &str) -> Vec<f64> {
    rounds
        .iter()
        .filter_map(|(before, after)| Some(after.last(name)? - before.last(name)?))
        .collect()
}

/// Gets the median of `values`, which must not be empty.
fn median(values: &[f64]) -> f64 {
    let sorted = sorted(values);
    let middle = sorted.len() / 2;
    if sorted.len() % 2 == 1 {
        sorted[middle]
    } else {
        f64::midpoint(sorted[middle - 1], sorted[middle])
    }
}

/// Gets the 90th percentile of `values`, which must not be empty.
fn ninetieth(values: &[f64]) -> f64 {
    sorted(values)[values.len() * 9 / 10]
}

fn sorted(values: &[f64]) -> Vec<f64> {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    sorted
}

/// Gets the 95 % bootstrap interval of the median of `values`, which must not be empty.
fn interval(values: &[f64], random: &mut Random) -> (f64, f64) {
    let mut medians: Vec<f64> = (0..RESAMPLES)
        .map(|_| {
            let sample: Vec<f64> = (0..values.len())
                .map(|_| values[random.below(values.len())])
                .collect();
            median(&sample)
        })
        .collect();
    medians.sort_by(f64::total_cmp);
    let tail = RESAMPLES / 40;
    (medians[tail], medians[RESAMPLES - 1 - tail])
}

/// A linear congruential generator (Knuth's MMIX constants). Its high bits are random enough for an
/// order and a bootstrap.
struct Random(u64);

impl Random {
    /// Gets a number from 0 up to, and not including, `limit`.
    fn below(&mut self, limit: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        usize::try_from(self.0 >> 33).expect("31 bits") % limit
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Comparison, DEFAULT_ROUNDS, Marks, Random, Request, SEED, interval, median, ninetieth,
        no_marks, paired_differences, parse, report,
    };

    fn request(line: &str) -> Result<Request, String> {
        parse(line.split_whitespace().map(ToString::to_string))
    }

    fn marks(line: &str) -> Marks {
        Marks::parse(line).expect("a startup line")
    }

    #[test]
    fn the_command_line_gives_a_comparison_or_a_command() {
        assert_eq!(
            request(""),
            Ok(Request::Compare(Comparison {
                rounds: DEFAULT_ROUNDS,
                against: None,
                lock_options: Vec::new(),
            }))
        );
        assert_eq!(
            request("--rounds 5 --against old.exe -- --message --rounds"),
            Ok(Request::Compare(Comparison {
                rounds: 5,
                against: Some("old.exe".into()),
                lock_options: vec!["--message".into(), "--rounds".into()],
            }))
        );
        assert_eq!(
            request("--run cargo test -- --help"),
            Ok(Request::Run(
                ["cargo", "test", "--", "--help"].map(String::from).to_vec()
            ))
        );
        assert!(request("--rounds 0").is_err());
        assert!(request("--run").is_err());
        assert!(request("--message").is_err());
    }

    #[test]
    fn a_startup_line_gives_each_mark_and_any_other_line_gives_none() {
        let start = marks("startup main=11.412 shown=20.5 shown=22.031\r\n");
        assert_eq!(start.0.len(), 3);
        assert_eq!(start.last("main"), Some(11.412));
        assert_eq!(start.last("shown"), Some(22.031), "the last monitor");
        assert_eq!(start.last("painted"), None);
        assert_eq!(Marks::parse("overlay-lock: startup main=1"), None);
        assert_eq!(Marks::parse("startup main"), None);
        assert_eq!(Marks::parse("startup main=soon"), None);
    }

    #[test]
    fn the_median_and_the_ninetieth_percentile_need_no_order() {
        assert!((median(&[9.0, 1.0, 5.0]) - 5.0).abs() < 1e-9);
        assert!((median(&[9.0, 1.0, 5.0, 7.0]) - 6.0).abs() < 1e-9);
        let values: Vec<f64> = (0..10).rev().map(f64::from).collect();
        assert!((ninetieth(&values) - 9.0).abs() < 1e-9);
        assert!((ninetieth(&[4.0]) - 4.0).abs() < 1e-9);
    }

    #[test]
    fn a_lock_without_marks_names_its_cause() {
        assert!(no_marks(3, "").contains("another lock is running"));
        assert!(no_marks(0xC000_0005, "").contains("exit code 0xc0000005"));
    }

    /// The pairs matter: the medians of the two builds alone would give another difference.
    #[test]
    fn a_paired_difference_compares_the_starts_of_one_round() {
        let rounds = [
            (marks("startup covered=10.0"), marks("startup covered=8.0")),
            (marks("startup covered=50.0"), marks("startup covered=47.0")),
            (marks("startup covered=20.0"), marks("startup main=1.0")),
        ];
        assert_eq!(paired_differences(&rounds, "covered"), [-2.0, -3.0]);
        assert_eq!(paired_differences(&rounds, "main"), [0.0; 0]);
        let report = report(&rounds, &mut Random(SEED));
        assert!(report.contains("-2.50 [-3.00, -2.00]"), "{report}");
    }

    #[test]
    fn the_interval_holds_the_median_and_excludes_zero_only_for_a_real_change() {
        let noise: Vec<f64> = (-10..=10).map(f64::from).collect();
        let (low, high) = interval(&noise, &mut Random(SEED));
        assert!(low < 0.0 && high > 0.0, "[{low}, {high}]");
        let gain: Vec<f64> = noise.iter().map(|value| value - 20.0).collect();
        let (low, high) = interval(&gain, &mut Random(SEED));
        assert!(low < -20.0 && -20.0 < high && high < 0.0, "[{low}, {high}]");
    }
}
