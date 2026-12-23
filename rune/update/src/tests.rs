//! Expected results come from NAU-903's acceptance criteria and the trust contract agreed with
//! NAU-904.

use std::cell::{Cell, RefCell};
use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use crate::apply::{Job, Outcome, System, finish};
use crate::download::Source;
use crate::installed::{Edition, edition};
use crate::release::{Listed, newest};
use crate::trust::{Authenticode, Held, Publisher, Signed, Trust, accept};
use crate::{Problem, Release, Version};

fn v(s: &str) -> Version {
    s.parse().unwrap()
}

fn folder() -> PathBuf {
    static N: AtomicU32 = AtomicU32::new(0);
    let n = N.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("work-time-update-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// A release as GitHub lists it, with the Windows setup unless `setup` is false.
fn listed(tag: &str, prerelease: bool, draft: bool, setup: bool) -> Listed {
    let name = if setup {
        format!("WorkTime-{}-windows-x64-setup.exe", &tag[1..])
    } else {
        format!("WorkTime-{}-macos-arm64.dmg", &tag[1..])
    };
    serde_json::from_value(serde_json::json!({
        "tag_name": tag, "prerelease": prerelease, "draft": draft,
        "html_url": "https://example.invalid/elsewhere",
        "assets": [{"name": name, "size": 9, "browser_download_url": "https://example.invalid/x"}],
    }))
    .unwrap()
}

fn offered(installed: &str, list: &[Listed]) -> Option<String> {
    newest(list, &v(installed)).map(|r| r.version.to_string())
}

#[test]
fn an_alpha_copy_is_offered_the_highest_newer_version_whatever_the_list_order() {
    let list = [
        listed("v0.1.0-alpha.9", true, false, true),
        listed("v0.1.0-alpha.10", true, false, true),
        listed("v0.1.0-alpha.6", true, false, true),
    ];
    assert_eq!(
        offered("0.1.0-alpha.6", &list).as_deref(),
        Some("0.1.0-alpha.10")
    );
    let stable = [
        listed("v0.1.0-rc.1", true, false, true),
        listed("v0.1.0", false, false, true),
    ];
    assert_eq!(offered("0.1.0-alpha.6", &stable).as_deref(), Some("0.1.0"));
}

#[test]
fn equal_and_older_versions_are_not_offered() {
    let list = [
        listed("v0.1.0-alpha.5", true, false, true),
        listed("v0.1.0-alpha.6", true, false, true),
    ];
    assert_eq!(offered("0.1.0-alpha.6", &list), None);
    assert_eq!(offered("0.1.0", &list), None);
}

#[test]
fn drafts_other_platforms_and_malformed_versions_are_not_offered() {
    let list = [
        listed("v0.2.0-alpha.1", true, true, true),
        listed("v0.3.0-alpha.1", true, false, false),
        listed("v0.4.0-alpha.01", true, false, true),
        listed("v0.5.0/../../x", true, false, true),
        listed("v0.6.0-alpha 1", true, false, true),
    ];
    assert_eq!(offered("0.1.0-alpha.6", &list), None);
}

#[test]
fn a_stable_copy_stays_on_stable_releases() {
    let list = [
        listed("v0.3.0-alpha.1", true, false, true),
        listed("v0.4.0", true, false, true),
        listed("v0.2.0", false, false, true),
    ];
    assert_eq!(offered("0.1.0", &list).as_deref(), Some("0.2.0"));
}

/// Serves `body` once for any path, claiming it is `claims` bytes long.
fn server(body: Vec<u8>, claims: usize) -> Source {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = [0; 4096];
        let _ = stream.read(&mut request);
        let head =
            format!("HTTP/1.1 200 OK\r\nContent-Length: {claims}\r\nConnection: close\r\n\r\n");
        let _ = stream.write_all(head.as_bytes());
        let _ = stream.write_all(&body);
    });
    Source {
        list: at.clone(),
        files: at,
        plain: true,
    }
}

fn release(size: u64) -> Release {
    Release {
        version: v("0.1.0-alpha.7"),
        size,
    }
}

fn files(dir: &Path) -> Vec<String> {
    fs::read_dir(dir)
        .unwrap()
        .map(|f| f.unwrap().file_name().into_string().unwrap())
        .collect()
}

#[test]
fn a_whole_download_lands_under_its_release_name_and_reports_progress() {
    let dir = folder();
    let seen = Cell::new(0);
    let got = server(b"the setup".to_vec(), 9)
        .fetch(&release(9), &dir, &|n| seen.set(n), &|| true)
        .unwrap();
    assert_eq!(
        got,
        dir.join("WorkTime-0.1.0-alpha.7-windows-x64-setup.exe")
    );
    assert_eq!(fs::read(got).unwrap(), b"the setup");
    assert_eq!(seen.get(), 9);
}

#[test]
fn a_short_long_cancelled_or_unreachable_download_leaves_no_file() {
    let dir = folder();
    let fetch = |source: Source, wanted: bool| {
        source
            .fetch(&release(9), &dir, &|_| {}, &|| wanted)
            .unwrap_err()
    };
    assert_eq!(fetch(server(b"the".to_vec(), 9), true), Problem::Incomplete);
    assert_eq!(fetch(server(b"the".to_vec(), 3), true), Problem::Incomplete);
    assert_eq!(
        fetch(server(b"the setup and more".to_vec(), 18), true),
        Problem::Incomplete
    );
    assert_eq!(
        fetch(server(b"the setup".to_vec(), 9), false),
        Problem::Cancelled
    );
    let gone = Source {
        list: "http://127.0.0.1:1".into(),
        files: "http://127.0.0.1:1".into(),
        plain: true,
    };
    assert_eq!(gone.check(&v("0.1.0-alpha.6")), Err(Problem::Offline));
    assert_eq!(fetch(gone, true), Problem::Offline);
    assert_eq!(files(&dir), Vec::<String>::new());
}

#[test]
fn the_real_source_refuses_plain_http() {
    let mut source = server(b"the setup".to_vec(), 9);
    source.plain = Source::github().plain;
    let got = source.fetch(&release(9), &folder(), &|_| {}, &|| true);
    assert_eq!(got, Err(Problem::Offline));
}

const SUBJECT: &str = "CN=Example Publisher, O=Example Publisher, C=ID";
const IDENTITY: &str = "1.3.6.1.4.1.311.97.1.2.3";

fn setup_says() -> Signed {
    Signed {
        subject: SUBJECT.into(),
        identities: vec!["1.3.6.1.5.5.7.3.3".into(), IDENTITY.into()],
        product: "Work Time".into(),
        version: "0.1.0-alpha.7".into(),
        file_name: "WorkTime-0.1.0-alpha.7-windows-x64-setup.exe".into(),
    }
}

#[test]
fn only_the_named_publishers_setup_of_the_offered_version_is_accepted() {
    let pin = |identity: Option<&str>| {
        vec![Publisher {
            subject: SUBJECT.into(),
            identity: identity.map(Into::into),
        }]
    };
    let offered = v("0.1.0-alpha.7");
    let refused = Err(Problem::Untrusted);
    assert_eq!(accept(&setup_says(), &pin(None), &offered), Ok(()));
    assert_eq!(
        accept(&setup_says(), &pin(Some(IDENTITY)), &offered),
        Ok(())
    );
    let other_profile = pin(Some("1.3.6.1.4.1.311.97.9.9.9"));
    assert_eq!(accept(&setup_says(), &other_profile, &offered), refused);
    assert_eq!(accept(&setup_says(), &[], &offered), refused);
    let changes: [fn(&mut Signed); 5] = [
        |s| s.subject = "CN=Example Publisher".into(),
        |s| s.product = "Another App".into(),
        |s| s.version = "0.1.0-alpha.6".into(),
        |s| s.version = String::new(),
        |s| s.file_name = "work-time.exe".into(),
    ];
    for change in changes {
        let mut signed = setup_says();
        change(&mut signed);
        assert_eq!(accept(&signed, &pin(None), &offered), refused, "{signed:?}");
    }
}

#[test]
fn a_build_with_no_publisher_can_install_nothing() {
    let trust = Authenticode {
        publishers: crate::trust::publishers(),
    };
    assert!(!trust.ready());
    let setup = folder().join("setup.exe");
    fs::write(&setup, "unsigned").unwrap();
    assert_eq!(
        trust.check(&setup, &v("0.1.0-alpha.7")).unwrap_err(),
        Problem::Untrusted
    );
}

#[test]
fn only_the_program_the_setup_installed_is_an_installed_copy() {
    let (installed, elsewhere) = (folder(), folder());
    let (app, portable) = (
        installed.join("work-time.exe"),
        elsewhere.join("work-time.exe"),
    );
    fs::write(&app, "app").unwrap();
    fs::write(&portable, "app").unwrap();
    let entry = |version: &str| Some((installed.clone(), version.to_owned()));
    assert_eq!(
        edition(&app, entry("0.1.0-alpha.6")),
        Edition::Installed {
            version: v("0.1.0-alpha.6"),
            app: app.clone()
        }
    );
    assert_eq!(
        edition(&portable, entry("0.1.0-alpha.6")),
        Edition::Portable
    );
    assert_eq!(edition(&app, entry("unknown")), Edition::Portable);
    assert_eq!(edition(&app, None), Edition::Portable);
}

struct Says(Result<(), Problem>);

impl Trust for Says {
    fn ready(&self) -> bool {
        true
    }
    fn check(&self, setup: &Path, _: &Version) -> Result<Held, Problem> {
        self.0.map(|()| Held::new(fs::File::open(setup).unwrap()))
    }
}

/// A computer whose setup writes `writes` over the program and exits with `finishes`.
struct Computer {
    writes: Option<&'static str>,
    finishes: bool,
    registers: &'static str,
    did: RefCell<Vec<&'static str>>,
}

impl System for Computer {
    fn run(&self, _: &Path, folder: &Path) -> bool {
        self.did.borrow_mut().push("setup");
        let app = folder.join("work-time.exe");
        match self.writes {
            Some(new) => fs::write(app, new).unwrap(),
            None => fs::remove_file(app).unwrap(),
        }
        self.finishes
    }
    fn version(&self) -> Option<String> {
        Some(self.registers.into())
    }
    fn open(&self, _: &Path) {
        self.did.borrow_mut().push("open");
    }
}

/// Runs one swap: how it ended, what the computer did, the program left behind, and what the
/// app is told when it opens.
fn swap(
    trust: Says,
    computer: Computer,
) -> (Result<(), Problem>, Vec<&'static str>, String, Outcome) {
    let (home, updates) = (folder(), folder());
    let job = Job {
        setup: updates.join("WorkTime-0.1.0-alpha.7-windows-x64-setup.exe"),
        version: v("0.1.0-alpha.7"),
        app: home.join("work-time.exe"),
    };
    fs::write(&job.app, "old").unwrap();
    fs::write(&job.setup, "setup").unwrap();
    job.prepare().unwrap();
    let ended = job.apply(&trust, &computer);
    let app = fs::read_to_string(&job.app).unwrap();
    let outcome = finish(&updates).unwrap();
    assert_eq!(finish(&updates), None, "an outcome is told once");
    assert_eq!(files(&updates), Vec::<String>::new());
    (ended, computer.did.into_inner(), app, outcome)
}

fn good() -> Computer {
    Computer {
        writes: Some("new"),
        finishes: true,
        registers: "0.1.0-alpha.7",
        did: RefCell::new(Vec::new()),
    }
}

#[test]
fn a_good_setup_replaces_the_program_and_opens_it() {
    let (ended, did, app, outcome) = swap(Says(Ok(())), good());
    assert_eq!(
        (ended, did, app.as_str()),
        (Ok(()), vec!["setup", "open"], "new")
    );
    assert_eq!(
        (outcome.version.as_str(), outcome.problem),
        ("0.1.0-alpha.7", None)
    );
}

#[test]
fn a_setup_that_stopped_being_trusted_never_runs_and_the_old_program_opens() {
    let (ended, did, app, outcome) = swap(Says(Err(Problem::Untrusted)), good());
    assert_eq!(ended, Err(Problem::Untrusted));
    assert_eq!((did, app.as_str()), (vec!["open"], "old"));
    assert_eq!(outcome.problem, Some(Problem::Untrusted));
}

#[test]
fn a_setup_that_fails_leaves_the_old_program_working() {
    let failing = [
        Computer {
            finishes: false,
            ..good()
        },
        Computer {
            finishes: false,
            writes: None,
            ..good()
        },
        Computer {
            registers: "0.1.0-alpha.6",
            ..good()
        },
    ];
    for computer in failing {
        let (ended, did, app, outcome) = swap(Says(Ok(())), computer);
        assert_eq!(ended, Err(Problem::Setup));
        assert_eq!((did, app.as_str()), (vec!["setup", "open"], "old"));
        assert_eq!(outcome.problem, Some(Problem::Setup));
    }
}
