//! Expected results come from NAU-903's acceptance criteria and the trust contract agreed with
//! NAU-904.

use std::cell::{Cell, RefCell};
use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use crate::apply::{FLAG, Job, Outcome, System, finish, is_helper, outcome};
use crate::download::Source;
use crate::installed::{Edition, edition};
use crate::owner::{self, Approved};
use crate::release::{Listed, newest};
use crate::trust::{Authenticode, Held, Publisher, Signed, Trust, accept, pinned, publishers};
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
fn a_release_says_whether_the_owner_signed_its_setup() {
    let with = |extra: &str| {
        let list: Listed = serde_json::from_value(serde_json::json!({
            "tag_name": "v0.1.0-alpha.7", "prerelease": true, "draft": false,
            "assets": [{"name": "WorkTime-0.1.0-alpha.7-windows-x64-setup.exe", "size": 9},
                       {"name": extra, "size": 300}],
        }))
        .unwrap();
        newest(&[list], &v("0.1.0-alpha.6")).unwrap().signed
    };
    assert!(with("WorkTime-0.1.0-alpha.7-windows-x64-setup.exe.minisig"));
    assert!(!with(
        "WorkTime-0.1.0-alpha.6-windows-x64-setup.exe.minisig"
    ));
    assert!(!with("SHA256SUMS"));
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

/// Serves a signature and then `body`, claiming it is `claims` bytes long.
fn server(body: Vec<u8>, claims: usize) -> Source {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for (body, claims) in [(GOOD.as_bytes().to_vec(), GOOD.len()), (body, claims)] {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0; 4096];
            let _ = stream.read(&mut request);
            let head =
                format!("HTTP/1.1 200 OK\r\nContent-Length: {claims}\r\nConnection: close\r\n\r\n");
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&body);
        }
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
        signed: true,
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
    assert_eq!(fs::read(&got).unwrap(), b"the setup");
    assert_eq!(
        fs::read(owner::signature_of(&got)).unwrap(),
        GOOD.as_bytes()
    );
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

/// Throwaway minisign keys; `fixtures/` holds what they signed with minisign 2.0.1.
const OWNER: &str = "RWRw+4oTLeM413nNmSqLbABxBAq1W5CjvSOhhoWe98Rr9qPU/ts3Lq4e";
const STRANGER: &str = "RWS0Sgds/mc1qD93tb49HHcbwL+RPlgfaB97gv5JjX1bwre5V+o3LAhd";
const POST_QUANTUM: &str = "U0x80m8FzQVV3fkQxZmafWrQAQXjFJcNNZr5SMe7YIzSdA1b7g4TVp7/";
/// The owner's signature of "the setup" as 0.1.0-alpha.7.
const GOOD: &str = include_str!("fixtures/good.minisig");

fn approved(setup: &[u8], signature: &str, key: &str) -> Result<Approved, Problem> {
    let file = folder().join("setup.exe");
    fs::write(&file, setup).unwrap();
    let file = fs::File::open(file).unwrap();
    let keys = [owner::key(key).unwrap()];
    owner::approve(&file, signature, &keys, &v("0.1.0-alpha.7"))
}

const SUBJECT: &str = "CN=Example Publisher, O=Example Publisher, C=ID";
const IDENTITY: &str = "1.3.6.1.4.1.311.97.990309390.766961637.194916062.941502583";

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
    let owner = approved(b"the setup", GOOD, OWNER).unwrap();
    let accept = |signed: &Signed, pins: &[Publisher], version: &Version| {
        accept(&owner, signed, pins, version)
    };
    let refused = Err(Problem::Untrusted);
    assert_eq!(
        accept(&setup_says(), &pin(Some(IDENTITY)), &offered),
        Ok(())
    );
    let other_profile = pin(Some("1.3.6.1.4.1.311.97.5.6.7.8"));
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
        assert_eq!(
            accept(&signed, &pin(Some(IDENTITY)), &offered),
            refused,
            "{signed:?}"
        );
    }
}

/// One foundation signs for many projects under its own name, and another project's file can say
/// it is Work Time. Only the owner's signature tells them apart.
#[test]
fn a_publisher_shared_with_other_projects_is_enough_only_with_the_owners_signature() {
    let shared = [Publisher {
        subject: SUBJECT.into(),
        identity: None,
    }];
    let offered = v("0.1.0-alpha.7");
    let theirs = b"another project's setup";
    assert_eq!(approved(theirs, GOOD, OWNER), Err(Problem::Untrusted));
    let ours = approved(b"the setup", GOOD, OWNER).unwrap();
    assert_eq!(accept(&ours, &setup_says(), &shared, &offered), Ok(()));
}

#[test]
fn only_the_owners_signature_of_these_bytes_as_this_release_approves_them() {
    assert!(approved(b"the setup", GOOD, OWNER).is_ok());
    let refused: [(&str, &[u8], &str); 12] = [
        ("no signature", b"the setup", ""),
        ("text", b"the setup", "signed by the owner"),
        (
            "another key",
            b"the setup",
            include_str!("fixtures/another-key.minisig"),
        ),
        ("changed bytes", b"the setuP", GOOD),
        ("added bytes", b"the setup\0", GOOD),
        ("cut short", b"the setu", GOOD),
        (
            "other bytes",
            b"the setup",
            include_str!("fixtures/other-bytes.minisig"),
        ),
        (
            "an older setup",
            b"the older setup",
            include_str!("fixtures/older-setup.minisig"),
        ),
        (
            "another version",
            b"the setup",
            include_str!("fixtures/another-version.minisig"),
        ),
        (
            "another target",
            b"the setup",
            include_str!("fixtures/another-target.minisig"),
        ),
        (
            "an edited line",
            b"the setup",
            include_str!("fixtures/edited-line.minisig"),
        ),
        (
            "another project",
            b"the setup",
            include_str!("fixtures/another-repository.minisig"),
        ),
    ];
    for (what, bytes, signature) in refused {
        assert_eq!(
            approved(bytes, signature, OWNER),
            Err(Problem::Untrusted),
            "{what}"
        );
    }
    let old_format = include_str!("fixtures/legacy.minisig");
    assert_eq!(
        approved(b"the setup", old_format, OWNER),
        Err(Problem::Untrusted)
    );
    assert_eq!(
        approved(b"the setup", GOOD, STRANGER),
        Err(Problem::Untrusted)
    );
}

#[test]
fn an_owner_key_list_in_any_other_form_trusts_no_key() {
    let list = |json: &str| owner::pinned(json).len();
    assert_eq!(list(&format!(r#"{{"keys": ["{OWNER}"]}}"#)), 1);
    assert_eq!(
        list(&format!(r#"{{"keys": ["{OWNER}", "{STRANGER}"]}}"#)),
        2
    );
    let others = [
        String::new(),
        format!(r#"["{OWNER}"]"#),
        format!(r#"{{"keys": "{OWNER}"}}"#),
        format!(r#"{{"keys": ["{OWNER}"], "also": 1}}"#),
        format!(r#"{{"keys": ["{OWNER}", "{OWNER}"]}}"#),
        format!(r#"{{"keys": ["{STRANGER}"], "keys": ["{OWNER}"]}}"#),
        format!(r#"[["{OWNER}"]]"#),
        format!(r#"{{"keys": ["{OWNER}", "RWshort"]}}"#),
        format!(r#"{{"keys": ["{OWNER}", null]}}"#),
        format!(r#"{{"keys": [" {OWNER}"]}}"#),
        format!(r#"{{"keys": ["{OWNER}", "{POST_QUANTUM}"]}}"#),
    ];
    for json in others {
        assert_eq!(list(&json), 0, "{json}");
    }
}

/// Changes with the first real key, together with docs/update-signing.md.
#[test]
fn this_build_can_install_nothing_because_no_owner_key_is_pinned() {
    let trust = Authenticode::pinned();
    assert_eq!(trust.owner, []);
    assert!(!trust.ready());
}

#[test]
fn the_app_trusts_exactly_the_publishers_packaging_signs_with() {
    let file =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packaging/rune/windows-trust.json");
    let file: serde_json::Value = serde_json::from_slice(&fs::read(file).unwrap()).unwrap();
    let listed: Vec<_> = file["publishers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| Publisher {
            subject: p["subject"].as_str().unwrap().into(),
            identity: p["identity"].as_str().map(Into::into),
        })
        .collect();
    assert_eq!(publishers(), listed);
}

#[test]
fn a_publisher_list_in_any_other_form_trusts_no_one() {
    let entry = format!(r#"{{"subject": "{SUBJECT}", "identity": "{IDENTITY}"}}"#);
    let good = pinned(&format!(r#"{{"publishers": [{entry}]}}"#));
    assert_eq!(good.len(), 1);
    assert_eq!(good[0].identity.as_deref(), Some(IDENTITY));
    let nameless = r#"{"publishers": [{"subject": "CN=Another", "identity": null}]}"#;
    assert_eq!(pinned(nameless).len(), 1);
    let others = [
        String::new(),
        format!("[{entry}]"),
        format!(r#"{{"publishers": {entry}}}"#),
        format!(r#"{{"publishers": [{entry}], "also": []}}"#),
        format!(r#"{{"publishers": [{entry}, {{"thumbprint": "00"}}]}}"#),
        format!(r#"{{"publishers": [{entry}]"#),
        format!(r#"[[{entry}]]"#),
        format!(r#"{{"publishers": [["{SUBJECT}", "{IDENTITY}"]]}}"#),
        format!(r#"{{"publishers": [{entry}, {entry}]}}"#),
        format!(r#"{{"publishers": [], "publishers": [{entry}]}}"#),
        format!(
            r#"{{"publishers": [{{"subject": "{SUBJECT}", "identity": "{IDENTITY}", "identity": null}}]}}"#
        ),
        format!(r#"{{"publishers": [{entry}, {{"subject": "CN=Another"}}]}}"#),
        format!(r#"{{"publishers": [{entry}, {{"subject": " CN=Another", "identity": null}}]}}"#),
        format!(r#"{{"publishers": [{entry}, {{"subject": "", "identity": null}}]}}"#),
        format!(r#"{{"publishers": [{entry}, {{"subject": "CN=Another", "identity": "1.x"}}]}}"#),
        format!(r#"{{"publishers": [{entry}, {{"subject": "CN=Another", "identity": ""}}]}}"#),
        format!(r#"{{"publishers": [{entry}, {{"subject": "CN=Another", "identity": 1.3}}]}}"#),
    ];
    for json in others {
        assert_eq!(pinned(&json), Vec::new(), "{json}");
    }
}

#[test]
fn a_build_installs_only_with_both_a_publisher_and_an_owner_key() {
    let publisher = Publisher {
        subject: SUBJECT.into(),
        identity: None,
    };
    let trust = |publisher: Option<&Publisher>, key: Option<&str>| Authenticode {
        publishers: publisher.cloned().into_iter().collect(),
        owner: key.and_then(owner::key).into_iter().collect(),
    };
    let setup = folder().join("setup.exe");
    fs::write(&setup, "the setup").unwrap();
    fs::write(owner::signature_of(&setup), GOOD).unwrap();
    let all = trust(Some(&publisher), Some(OWNER));
    assert_eq!(all.ready(), cfg!(windows));
    for trust in [
        trust(None, None),
        trust(Some(&publisher), None),
        trust(None, Some(OWNER)),
    ] {
        assert!(!trust.ready());
        assert_eq!(
            trust.check(&setup, &v("0.1.0-alpha.7")).unwrap_err(),
            Problem::Untrusted
        );
    }
    // The owner's signature doesn't stand in for Windows' own.
    assert_eq!(
        all.check(&setup, &v("0.1.0-alpha.7")).unwrap_err(),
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
    /// Locks the program after breaking it, so it can't be put back.
    stuck: bool,
    did: RefCell<Vec<&'static str>>,
}

impl System for Computer {
    fn run(&self, _: &Path, folder: &Path) -> bool {
        self.did.borrow_mut().push("setup");
        let app = folder.join("work-time.exe");
        if self.stuck {
            // A folder that isn't empty can't be replaced by a file.
            fs::remove_file(&app).unwrap();
            fs::create_dir_all(app.join("in the way")).unwrap();
            return false;
        }
        match self.writes {
            Some(new) => fs::write(app, new).unwrap(),
            None => fs::remove_file(app).unwrap(),
        }
        self.finishes
    }
    fn version(&self) -> Option<String> {
        let ran = self.did.borrow().contains(&"setup");
        Some(if ran { self.registers } else { "0.1.0-alpha.6" }.into())
    }
    fn open(&self, program: &Path) {
        let helper = program.ends_with("work-time-update.exe");
        self.did
            .borrow_mut()
            .push(if helper { "open the copy" } else { "open" });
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
    fs::write(home.join("work-time.old"), "someone's backup").unwrap();
    drop(job.stage().unwrap());
    let ended = job.apply(&trust, &computer);
    let app = fs::read_to_string(&job.app).unwrap();
    let mut beside = files(&home);
    beside.sort();
    assert_eq!(beside, ["work-time.exe", "work-time.old"]);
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
        stuck: false,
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

fn waiting() -> (Job, PathBuf) {
    let (home, updates) = (folder(), folder());
    let job = Job {
        setup: updates.join("WorkTime-0.1.0-alpha.7-windows-x64-setup.exe"),
        version: v("0.1.0-alpha.7"),
        app: home.join("work-time.exe"),
    };
    fs::write(&job.app, "old").unwrap();
    fs::write(&job.setup, "setup").unwrap();
    fs::write(owner::signature_of(&job.setup), GOOD).unwrap();
    (job, updates.join("work-time-update.exe"))
}

#[test]
fn an_old_program_that_cannot_be_put_back_still_opens_from_its_copy() {
    let (job, helper) = waiting();
    drop(job.stage().unwrap());
    let computer = Computer {
        stuck: true,
        ..good()
    };
    assert_eq!(job.apply(&Says(Ok(())), &computer), Err(Problem::Setup));
    assert_eq!(computer.did.into_inner(), ["setup", "open the copy"]);
    assert_eq!(fs::read(&helper).unwrap(), b"old");
    let updates = helper.parent().unwrap();
    assert!(is_helper(&helper, updates) && !is_helper(&job.app, updates));
    assert_eq!(outcome(updates).unwrap().problem, Some(Problem::Setup));
}

#[test]
fn a_program_someone_else_installed_meanwhile_is_left_alone() {
    let (job, _) = waiting();
    drop(job.stage().unwrap());
    fs::write(&job.app, "newer").unwrap();
    let computer = good();
    assert!(job.apply(&Says(Ok(())), &computer).is_err());
    assert!(computer.did.borrow().is_empty(), "nothing runs or opens");
    assert_eq!(fs::read(&job.app).unwrap(), b"newer");
}

#[test]
fn a_version_that_is_no_longer_newer_never_runs() {
    struct Current(Computer);
    impl System for Current {
        fn run(&self, setup: &Path, folder: &Path) -> bool {
            self.0.run(setup, folder)
        }
        fn version(&self) -> Option<String> {
            Some("0.1.0-alpha.7".into())
        }
        fn open(&self, app: &Path) {
            self.0.open(app);
        }
    }
    let (job, _) = waiting();
    drop(job.stage().unwrap());
    let computer = Current(good());
    assert_eq!(job.apply(&Says(Ok(())), &computer), Err(Problem::Setup));
    assert_eq!(computer.0.did.into_inner(), ["open"]);
}

#[test]
fn only_the_helper_does_an_update_and_only_to_a_newer_version_of_the_installed_copy() {
    let (job, helper) = waiting();
    drop(job.stage().unwrap());
    let updates = helper.parent().unwrap();
    let home = job.app.parent().unwrap().to_path_buf();
    let asked = |args: &[&str], program: &Path, have: Option<&str>| {
        let args: Vec<std::ffi::OsString> = args.iter().map(Into::into).collect();
        let entry = have.map(|have| (home.clone(), have.to_owned()));
        Job::asked(args.into_iter(), program, updates, entry)
    };
    let (new, old) = (["0.1.0-alpha.7"], Some("0.1.0-alpha.6"));
    assert_eq!(asked(&new, &helper, old), Some(job.clone()));

    let portable = folder().join("work-time.exe");
    fs::write(&portable, "old").unwrap();
    assert_eq!(asked(&new, &portable, old), None, "a portable copy");
    assert_eq!(asked(&new, &job.app, old), None, "the installed copy");
    assert_eq!(asked(&new, &helper, None), None, "nothing installed");
    for have in ["0.1.0-alpha.7", "0.1.0-alpha.8", "0.0.9", "unknown"] {
        assert_eq!(asked(&new, &helper, Some(have)), None, "over {have}");
    }
    assert_eq!(asked(&[], &helper, old), None);
    assert_eq!(asked(&["../x"], &helper, old), None);
    let extra = ["0.1.0-alpha.7", "C:\\other.exe"];
    assert_eq!(asked(&extra, &helper, old), None, "a path to open");
    assert_eq!(FLAG, "--apply-update");
}

#[test]
fn the_helper_is_a_fresh_copy_of_the_installed_program_with_nothing_beside_it() {
    let (job, helper) = waiting();
    let updates = helper.parent().unwrap();
    fs::write(&helper, "something else").unwrap();
    fs::write(updates.join("version.dll"), "planted").unwrap();
    fs::create_dir(updates.join("work-time-update.exe.local")).unwrap();
    let staged = job.stage().unwrap();
    assert_eq!(fs::read(&helper).unwrap(), b"old");
    assert_eq!(files(updates).len(), 3, "setup, signature and helper");
    assert!(owner::signature_of(&job.setup).is_file());
    if cfg!(windows) {
        assert!(fs::write(&helper, "changed").is_err());
        assert!(fs::remove_file(&helper).is_err());
        assert!(fs::rename(&helper, updates.join("moved.exe")).is_err());
        assert!(fs::rename(updates, updates.with_extension("moved")).is_err());
        assert_eq!(fs::read(&helper).unwrap(), b"old");
    }
    drop(staged);
}

#[cfg(unix)]
#[test]
fn an_updates_folder_that_leads_elsewhere_is_not_used() {
    let (mut job, helper) = waiting();
    let link = folder().join("updates");
    std::os::unix::fs::symlink(helper.parent().unwrap(), &link).unwrap();
    job.setup = link.join(job.setup.file_name().unwrap());
    let theirs = helper.with_file_name("theirs.txt");
    fs::write(&theirs, "keep").unwrap();
    assert_eq!(job.stage().unwrap_err(), Problem::Storage);
    assert!(theirs.is_file(), "nothing there is cleared");
}

/// Serves each page in turn and keeps what was asked for.
fn pages(pages: Vec<serde_json::Value>) -> (Source, std::thread::JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = format!("http://{}", listener.local_addr().unwrap());
    let asked = std::thread::spawn(move || {
        let answer = |page: serde_json::Value| {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0; 4096];
            let n = stream.read(&mut request).unwrap();
            let body = page.to_string();
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            stream.write_all(head.as_bytes()).unwrap();
            stream.write_all(body.as_bytes()).unwrap();
            let request = String::from_utf8_lossy(&request[..n]).into_owned();
            request.split(' ').nth(1).unwrap().to_owned()
        };
        pages.into_iter().map(answer).collect()
    });
    let source = Source {
        list: format!("{at}/list"),
        files: at,
        plain: true,
    };
    (source, asked)
}

#[test]
fn a_stable_version_behind_a_page_of_prereleases_is_found() {
    let row = |version: String, prerelease: bool| {
        serde_json::json!({"tag_name": format!("v{version}"), "draft": false,
            "prerelease": prerelease,
            "assets": [{"name": format!("WorkTime-{version}-windows-x64-setup.exe"), "size": 9}]})
    };
    let early = |n: usize| -> Vec<_> {
        (0..n)
            .map(|i| row(format!("0.3.0-alpha.{i}"), true))
            .collect()
    };
    let (source, asked) = pages(vec![
        early(100).into(),
        vec![row("0.2.0".into(), false)].into(),
    ]);
    let found = source.check(&v("0.1.0")).unwrap().unwrap();
    assert_eq!(found.version, v("0.2.0"));
    assert_eq!(
        asked.join().unwrap(),
        ["/list?per_page=100&page=1", "/list?per_page=100&page=2"]
    );

    // More pages than it reads: it can't say this is the newest.
    let (source, _) = pages(vec![early(100).into(); 10]);
    assert_eq!(source.check(&v("0.1.0")), Err(Problem::Offline));
}
