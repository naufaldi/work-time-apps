//! Updates as the person with an installed Windows copy meets them: the real app and service, a
//! loopback release server, and a stand-in for Windows' signature check. Expected results come
//! from NAU-903's acceptance criteria.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rune::{Key, KeyEvent, Mods};
use work_time_core::commands::StartFocusArgs;
use work_time_update::apply::Outcome;
use work_time_update::download::Source;
use work_time_update::installed::Edition;
use work_time_update::trust::{Authenticode, Held, Trust};
use work_time_update::{Problem, Version};

use super::{Host, Updates};
use crate::account::auth::{Account, AuthStatus};
use crate::app::SIZE;
use crate::engine::Command;
use crate::harness::{MIN, Rig, T0, temp_dir};
use crate::wiring::{Event, dispatch};

const DAY: i64 = 24 * 60 * MIN;
const SETUP: &str = "WorkTime-0.1.0-alpha.7-windows-x64-setup.exe";

/// A release server on this computer.
struct Server {
    source: Source,
    versions: Arc<Mutex<Vec<&'static str>>>,
    asked: Arc<Mutex<Vec<String>>>,
    /// While set, a download stops halfway and waits.
    hold: Arc<AtomicBool>,
    /// The owner hasn't signed these releases.
    unsigned: Arc<AtomicBool>,
}

const BODY: &[u8] = &[7; 2_000_000];

impl Server {
    fn start(versions: &[&'static str]) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = format!("http://{}", listener.local_addr().unwrap());
        let server = Server {
            source: Source {
                list: format!("{at}/list"),
                files: at,
                plain: true,
            },
            versions: Arc::new(Mutex::new(versions.to_vec())),
            asked: Arc::default(),
            hold: Arc::default(),
            unsigned: Arc::default(),
        };
        let (versions, asked, hold, unsigned) = (
            server.versions.clone(),
            server.asked.clone(),
            server.hold.clone(),
            server.unsigned.clone(),
        );
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (versions, asked, hold) = (versions.clone(), asked.clone(), hold.clone());
                let unsigned = unsigned.load(Ordering::SeqCst);
                std::thread::spawn(move || answer(stream, &versions, &asked, &hold, unsigned));
            }
        });
        server
    }

    fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }
}

fn answer(
    mut stream: TcpStream,
    versions: &Mutex<Vec<&str>>,
    asked: &Mutex<Vec<String>>,
    hold: &AtomicBool,
    unsigned: bool,
) {
    let mut request = [0; 4096];
    let n = stream.read(&mut request).unwrap_or(0);
    let request = String::from_utf8_lossy(&request[..n]).into_owned();
    let path = request
        .split([' ', '?'])
        .nth(1)
        .unwrap_or_default()
        .to_owned();
    asked.lock().unwrap().push(path.clone());
    let list: Vec<_> = versions
        .lock()
        .unwrap()
        .iter()
        .map(|v| {
            let setup = format!("WorkTime-{v}-windows-x64-setup.exe");
            let mut assets = vec![serde_json::json!({"name": setup, "size": BODY.len()})];
            if !unsigned {
                assets.push(serde_json::json!({"name": format!("{setup}.minisig"), "size": 300}));
            }
            serde_json::json!({"tag_name": format!("v{v}"), "draft": false, "prerelease": true,
                "assets": assets})
        })
        .collect();
    let body = if path == "/list" {
        serde_json::to_vec(&list).unwrap()
    } else if path.ends_with(".minisig") {
        b"signature".to_vec()
    } else {
        BODY.to_vec()
    };
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let (first, rest) = body.split_at(body.len() / 2);
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(first);
    while path.ends_with(".exe") && hold.load(Ordering::SeqCst) {
        std::thread::sleep(Duration::from_millis(10));
    }
    let _ = stream.write_all(rest);
}

/// Says what Windows' signature check would.
struct Signature(Result<(), Problem>);

impl Trust for Signature {
    fn ready(&self) -> bool {
        true
    }
    fn check(&self, setup: &Path, _: &Version) -> Result<Held, Problem> {
        self.0
            .map(|()| Held::new(std::fs::File::open(setup).unwrap()))
    }
}

fn installed(base: &Path) -> Edition {
    let app = base.join("installed").join("work-time.exe");
    std::fs::create_dir_all(app.parent().unwrap()).unwrap();
    std::fs::write(&app, "alpha.6").unwrap();
    Edition::Installed {
        version: "0.1.0-alpha.6".parse().unwrap(),
        app,
    }
}

fn updates(base: &Path, server: &Server, signature: Result<(), Problem>) -> Updates {
    Updates::new(
        base,
        installed(base),
        server.source.clone(),
        Box::new(Signature(signature)),
    )
}

fn launch(base: &Path, now: i64, updates: Updates) -> Rig {
    Rig::launch_with(base, now, SIZE, updates)
}

fn words(rig: &Rig) -> Vec<String> {
    rig.rt
        .elements()
        .into_iter()
        .filter(|e| !e.exiting && e.opacity > 0.0)
        .flat_map(|e| [e.text, e.label])
        .flatten()
        .collect()
}

fn says(rig: &Rig, part: &str) -> bool {
    words(rig).iter().any(|w| w.contains(part))
}

fn wait_for(rig: &mut Rig, part: &str) {
    for _ in 0..400 {
        rig.sync();
        if says(rig, part) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("never said {part:?}: {:#?}", words(rig));
}

fn button(rig: &Rig, name: &str) -> bool {
    rig.rt
        .find_by_role("button", name)
        .is_ok_and(|e| !e.exiting)
}

fn click(rig: &mut Rig, name: &str) {
    rig.rt
        .find_by_role("button", name)
        .unwrap_or_else(|e| panic!("no button {name:?}: {e:?}: {:#?}", words(rig)));
    rig.rt.click_by_role("button", name);
    rig.sync();
}

fn escape(rig: &mut Rig) {
    rig.rt.key(KeyEvent {
        key: Key::Escape,
        mods: Mods::default(),
    });
    rig.sync();
}

/// Lets a check that shows nothing finish.
fn after_a_check(rig: &mut Rig) {
    std::thread::sleep(Duration::from_millis(300));
    rig.sync();
}

fn open_account(rig: &mut Rig) {
    let chip = words(rig)
        .into_iter()
        .find(|w| w.starts_with("Account: "))
        .expect("the Account chip");
    click(rig, &chip);
}

const AVAILABLE: &str = "Update: Work Time 0.1.0-alpha.7 is available";
const READY: &str = "Update: Work Time 0.1.0-alpha.7 is ready to install";

#[test]
fn a_newer_version_is_offered_downloaded_and_installed_only_when_asked() {
    let base = temp_dir();
    let server = Server::start(&["0.1.0-alpha.6", "0.1.0-alpha.7", "0.1.0-alpha.5"]);
    let service = updates(&base, &server, Ok(()));
    let mut rig = launch(&base, T0, service.clone());
    wait_for(&mut rig, AVAILABLE);
    click(&mut rig, AVAILABLE);
    assert!(says(&rig, "You have 0.1.0-alpha.6."));
    assert_eq!(server.asked(), ["/list"], "nothing is downloaded unasked");

    server.hold.store(true, Ordering::SeqCst);
    click(&mut rig, "Download update");
    wait_for(&mut rig, "1.0 of 2.0 MB");
    assert!(!button(&rig, "Restart to update"));
    server.hold.store(false, Ordering::SeqCst);
    wait_for(&mut rig, "Work Time closes, updates and opens again.");
    assert_eq!(
        server.asked()[1..],
        [
            format!("/v0.1.0-alpha.7/{SETUP}.minisig"),
            format!("/v0.1.0-alpha.7/{SETUP}")
        ],
        "the owner's signature and one download"
    );
    assert!(
        service.leaving_for().is_none(),
        "not before the person says so"
    );

    // Something else took the helper's place while the update waited.
    std::fs::write(base.join("updates/work-time-update.exe"), "not Work Time").unwrap();
    click(&mut rig, "Restart to update");
    let update = service
        .leaving_for()
        .expect("the app closes for the update");
    let job = update.job();
    assert_eq!(job.version.to_string(), "0.1.0-alpha.7");
    assert_eq!(job.setup, base.join("updates").join(SETUP));
    let helper = std::fs::read(base.join("updates/work-time-update.exe")).unwrap();
    assert_eq!(helper, b"alpha.6", "the installed program does the update");
    dispatch(
        &mut rig.rt.state,
        Event::Engine(Command::StartFocus(StartFocusArgs {
            task_id: None,
            category: None,
        })),
    );
    rig.sync();
    assert_eq!(
        rig.rt.state.snapshot().unwrap().phase,
        "idle",
        "no session starts once the app is closing"
    );
    rig.quit();
}

#[test]
fn later_hides_a_version_for_a_week_but_not_a_newer_one() {
    let base = temp_dir();
    let server = Server::start(&["0.1.0-alpha.7"]);
    let mut rig = launch(&base, T0, updates(&base, &server, Ok(())));
    wait_for(&mut rig, AVAILABLE);
    click(&mut rig, AVAILABLE);
    click(&mut rig, "Later");
    assert!(!button(&rig, AVAILABLE));
    open_account(&mut rig);
    click(&mut rig, "See update 0.1.0-alpha.7");
    assert!(button(&rig, "Download update"), "still there when wanted");
    escape(&mut rig);
    assert!(!button(&rig, AVAILABLE));
    rig.quit();

    let mut rig = launch(&base, T0 + 6 * DAY, updates(&base, &server, Ok(())));
    after_a_check(&mut rig);
    assert!(!button(&rig, AVAILABLE), "kept across a relaunch");
    server.versions.lock().unwrap().push("0.1.0-alpha.8");
    rig.sleep(13 * 60 * MIN);
    wait_for(&mut rig, "Update: Work Time 0.1.0-alpha.8 is available");
    rig.quit();

    server.versions.lock().unwrap().pop();
    let mut rig = launch(&base, T0 + 7 * DAY, updates(&base, &server, Ok(())));
    wait_for(&mut rig, AVAILABLE);
    rig.quit();
}

#[test]
fn a_running_session_is_never_interrupted() {
    let base = temp_dir();
    let server = Server::start(&["0.1.0-alpha.7"]);
    let service = updates(&base, &server, Ok(()));
    let mut rig = launch(&base, T0, service.clone());
    wait_for(&mut rig, AVAILABLE);
    click(&mut rig, AVAILABLE);
    click(&mut rig, "Download update");
    wait_for(&mut rig, READY);
    let start = Event::Engine(Command::StartFocus(StartFocusArgs {
        task_id: None,
        category: None,
    }));
    dispatch(&mut rig.rt.state, start);

    // The window hasn't heard of the focus yet, so only the timer can refuse.
    let _ = rig.timer().read_wait(|_, _| ());
    assert!(rig.rt.state.resting(), "the window is behind the timer");
    let job = service.ready().unwrap();
    rig.rt.state.restart(job);
    assert!(service.leaving_for().is_none());

    rig.sync();
    assert!(says(&rig, "Finish your session first."));
    rig.rt.click_by_role("button", "Restart to update");
    rig.sync();
    assert!(service.leaving_for().is_none());

    assert_eq!(rig.rt.state.snapshot().unwrap().phase, "focus");
    rig.quit();
}

#[test]
fn an_untrusted_download_is_deleted_and_can_be_tried_again() {
    let base = temp_dir();
    let server = Server::start(&["0.1.0-alpha.7"]);
    let service = updates(&base, &server, Err(Problem::Untrusted));
    let mut rig = launch(&base, T0, service.clone());
    wait_for(&mut rig, AVAILABLE);
    click(&mut rig, AVAILABLE);
    click(&mut rig, "Download update");
    wait_for(&mut rig, "couldn't be verified as Work Time's");
    assert!(says(&rig, "You still have 0.1.0-alpha.6."));
    assert!(!button(&rig, "Restart to update"));
    assert_eq!(service.ready(), None);
    assert_eq!(left_in(&base.join("updates")), Vec::<PathBuf>::new());
    click(&mut rig, "Try again");
    wait_for(&mut rig, "couldn't be verified as Work Time's");
    assert_eq!(server.asked().len(), 5);
    rig.quit();
}

fn left_in(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .map(|f| f.unwrap().path())
        .collect()
}

#[test]
fn a_cancelled_download_is_offered_again_and_then_works() {
    let base = temp_dir();
    let server = Server::start(&["0.1.0-alpha.7"]);
    server.hold.store(true, Ordering::SeqCst);
    let mut rig = launch(&base, T0, updates(&base, &server, Ok(())));
    wait_for(&mut rig, AVAILABLE);
    click(&mut rig, AVAILABLE);
    click(&mut rig, "Download update");
    wait_for(&mut rig, "1.0 of 2.0 MB");
    click(&mut rig, "Cancel");
    click(&mut rig, "Download update");
    server.hold.store(false, Ordering::SeqCst);
    wait_for(&mut rig, READY);
    assert!(base.join("updates").join(SETUP).is_file());
    rig.quit();
}

#[test]
fn offline_is_silent_until_the_person_asks() {
    let base = temp_dir();
    let mut server = Server::start(&[]);
    server.source.list = "http://127.0.0.1:1".into();
    let mut rig = launch(&base, T0, updates(&base, &server, Ok(())));
    after_a_check(&mut rig);
    assert!(!says(&rig, "Update"));
    open_account(&mut rig);
    click(&mut rig, "Check for updates");
    wait_for(&mut rig, "Couldn't check for updates.");
    assert!(button(&rig, "Try again"));
    rig.quit();

    let server = Server::start(&["0.1.0-alpha.6"]);
    let mut rig = launch(&base, T0, updates(&base, &server, Ok(())));
    after_a_check(&mut rig);
    open_account(&mut rig);
    click(&mut rig, "Check for updates");
    wait_for(&mut rig, "Version 0.1.0-alpha.6 is the newest.");
    rig.quit();
}

#[test]
fn a_setup_that_failed_is_explained_once_when_the_app_opens() {
    let base = temp_dir();
    let server = Server::start(&["0.1.0-alpha.7"]);
    std::fs::create_dir_all(base.join("updates")).unwrap();
    let outcome = Outcome {
        version: "0.1.0-alpha.7".into(),
        problem: Some(Problem::Setup),
    };
    std::fs::write(
        base.join("updates/outcome.json"),
        serde_json::to_vec(&outcome).unwrap(),
    )
    .unwrap();
    let failed = "Update: Work Time 0.1.0-alpha.7 wasn't installed";
    let mut rig = launch(&base, T0, updates(&base, &server, Ok(())));
    after_a_check(&mut rig);
    click(&mut rig, failed);
    assert!(says(
        &rig,
        "The setup didn't finish. You still have 0.1.0-alpha.6."
    ));
    click(&mut rig, "Try again");
    wait_for(&mut rig, AVAILABLE);
    rig.quit();
    let mut rig = launch(&base, T0, updates(&base, &server, Ok(())));
    wait_for(&mut rig, AVAILABLE);
    rig.quit();
}

/// The updates folder's copy, open because the installed program couldn't be put back.
fn stand_in(base: &Path, server: &Server) -> Updates {
    let folder = base.join("updates");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("work-time-update.exe"), "alpha.6").unwrap();
    let signature = Box::new(Signature(Ok(())));
    Updates::new(base, Edition::StandIn, server.source.clone(), signature)
}

#[test]
fn a_copy_standing_in_for_a_broken_install_says_how_to_repair_it_at_every_launch() {
    let base = temp_dir();
    let server = Server::start(&["0.1.0-alpha.7"]);
    // First as after a full disk, which kept the outcome from being saved too.
    for launched in 1..=3 {
        if launched == 2 {
            let outcome = Outcome {
                version: "0.1.0-alpha.7".into(),
                problem: Some(Problem::Setup),
            };
            let outcome = serde_json::to_vec(&outcome).unwrap();
            std::fs::write(base.join("updates/outcome.json"), outcome).unwrap();
        }
        let mut rig = launch(&base, T0, stand_in(&base, &server));
        after_a_check(&mut rig);
        let words = "the installed Work Time can't open. This is a temporary copy";
        assert!(says(&rig, words), "launch {launched}: without being asked");
        assert!(button(&rig, "Open release page"));
        assert!(!button(&rig, "Try again") && !button(&rig, "Later"));
        escape(&mut rig);
        assert!(!button(&rig, "Open release page"));
        assert!(button(&rig, "Update: Work Time needs a repair"));
        open_account(&mut rig);
        click(&mut rig, "See what happened");
        assert!(button(&rig, "Open release page"), "still there when wanted");
        rig.quit();
    }
    assert!(base.join("updates/work-time-update.exe").is_file());
    assert_eq!(server.asked(), Vec::<String>::new());
}

#[test]
fn a_build_without_a_publisher_names_the_version_but_downloads_nothing() {
    let base = temp_dir();
    let server = Server::start(&["0.1.0-alpha.7"]);
    let no_publisher = Authenticode {
        publishers: Vec::new(),
        owner: Vec::new(),
    };
    let service = Updates::new(
        &base,
        installed(&base),
        server.source.clone(),
        Box::new(no_publisher),
    );
    let mut rig = launch(&base, T0, service.clone());
    wait_for(&mut rig, AVAILABLE);
    click(&mut rig, AVAILABLE);
    assert!(button(&rig, "Open release page"));
    assert!(!button(&rig, "Download update"));
    service.download(T0);
    after_a_check(&mut rig);
    assert_eq!(server.asked(), ["/list"]);
    rig.quit();
}

#[test]
fn a_release_the_owner_has_not_signed_is_only_linked_until_it_is() {
    let base = temp_dir();
    let server = Server::start(&["0.1.0-alpha.7"]);
    server.unsigned.store(true, Ordering::SeqCst);
    let service = updates(&base, &server, Ok(()));
    let mut rig = launch(&base, T0, service.clone());
    wait_for(&mut rig, AVAILABLE);
    click(&mut rig, AVAILABLE);
    assert!(says(&rig, "This version has to be installed by hand."));
    assert!(button(&rig, "Open release page"));
    assert!(!button(&rig, "Download update"));
    service.download(T0);
    after_a_check(&mut rig);
    assert_eq!(server.asked(), ["/list"]);

    server.unsigned.store(false, Ordering::SeqCst);
    rig.sleep(13 * 60 * MIN);
    for _ in 0..400 {
        rig.sync();
        if button(&rig, "Download update") {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(button(&rig, "Download update"));
    rig.quit();
}

#[test]
fn a_portable_copy_never_looks_or_changes_itself() {
    let base = temp_dir();
    let server = Server::start(&["0.1.0-alpha.7"]);
    let service = |edition| {
        Updates::new(
            &base,
            edition,
            server.source.clone(),
            Box::new(Signature(Ok(()))),
        )
    };
    let kept = base.join("updates").join(SETUP);
    std::fs::create_dir_all(kept.parent().unwrap()).unwrap();
    std::fs::write(&kept, "setup").unwrap();
    let mut rig = launch(&base, T0, service(Edition::Portable));
    after_a_check(&mut rig);
    open_account(&mut rig);
    assert!(says(&rig, "This portable copy doesn't update itself."));
    assert!(button(&rig, "Open downloads"));
    rig.quit();
    assert!(
        kept.is_file(),
        "the installed copy's update isn't its to clear"
    );
    let mut rig = launch(&base, T0, service(Edition::Elsewhere));
    after_a_check(&mut rig);
    open_account(&mut rig);
    assert!(!says(&rig, "update") && !says(&rig, "Version "));
    rig.quit();
    assert_eq!(server.asked(), Vec::<String>::new());
}

/// The bar keeps every control on screen with the update chip in it, even for a long address.
#[test]
fn the_update_chip_pushes_nothing_out_of_the_window() {
    let base = temp_dir();
    let server = Server::start(&["0.1.0-alpha.7"]);
    for signed_in in [false, true] {
        for width in [
            720.0, 721.0, 780.0, 781.0, 900.0, 1001.0, 1100.0, 1101.0, 1419.0, 1421.0,
        ] {
            let service = updates(&base, &server, Ok(()));
            let mut rig = Rig::launch_with(&base, T0, (width, 720.0), service);
            wait_for(&mut rig, AVAILABLE);
            if signed_in {
                let account = &mut rig.rt.state.account;
                let auth = &mut account.view.as_mut().unwrap().auth;
                auth.status = AuthStatus::SignedIn;
                auth.account = Some(Account {
                    id: "user_ana".into(),
                    email: Some("ana.wijayakusuma.long.address@example.com".into()),
                    name: None,
                });
                rig.rt.step_headless(1.0 / 60.0);
                rig.rt.step_headless(1.0 / 60.0);
            }
            let bar = [
                "updates/trigger",
                "mini-open",
                "notify/trigger",
                "account/trigger",
            ];
            for key in bar {
                let found = rig.rt.elements().into_iter();
                let [x, _, w, _] = found
                    .filter(|e| e.key.as_deref() == Some(key))
                    .map(|e| e.rect)
                    .next()
                    .unwrap_or_else(|| panic!("no {key} at {width}"));
                assert!(
                    x >= 0.0 && x + w <= width,
                    "{key} ends at {} of {width}, signed in: {signed_in}",
                    x + w
                );
            }
            rig.quit();
        }
    }
}

/// Every state at the default and the smallest window, for a person to look at:
/// `UPDATE_RENDERS=<folder> cargo test updates_renders -- --ignored`.
#[test]
#[ignore = "writes pictures"]
fn updates_renders() {
    let folder = PathBuf::from(std::env::var_os("UPDATE_RENDERS").expect("UPDATE_RENDERS"));
    for (size, at) in [(SIZE, "1100x720"), (crate::app::MIN_SIZE, "720x520")] {
        let shot = |rig: &mut Rig, name: &str| {
            for _ in 0..40 {
                rig.rt.frame(1.0 / 60.0);
            }
            let picture = rig.rt.capture_subtree_pixels("kit-root").unwrap();
            let (w, h, rgba) = picture.to_rgba().unwrap();
            let file = folder.join(format!("{name}__{at}__after.png"));
            rune::render::write_png(&file, w, h, &rgba).unwrap();
        };
        let base = temp_dir();
        let server = Server::start(&["0.1.0-alpha.7"]);
        let mut rig = Rig::launch_with(&base, T0, size, updates(&base, &server, Ok(())));
        wait_for(&mut rig, AVAILABLE);
        shot(&mut rig, "today");
        open_account(&mut rig);
        shot(&mut rig, "account");
        escape(&mut rig);
        click(&mut rig, AVAILABLE);
        shot(&mut rig, "available");
        server.hold.store(true, Ordering::SeqCst);
        click(&mut rig, "Download update");
        wait_for(&mut rig, "1.0 of 2.0 MB");
        shot(&mut rig, "downloading");
        server.hold.store(false, Ordering::SeqCst);
        wait_for(&mut rig, READY);
        shot(&mut rig, "ready");
        let args = StartFocusArgs {
            task_id: None,
            category: None,
        };
        dispatch(&mut rig.rt.state, Event::Engine(Command::StartFocus(args)));
        wait_for(&mut rig, "Finish your session first.");
        shot(&mut rig, "session-running");
        rig.quit();

        let base = temp_dir();
        let refused = updates(&base, &server, Err(Problem::Untrusted));
        let mut rig = Rig::launch_with(&base, T0, size, refused);
        wait_for(&mut rig, AVAILABLE);
        click(&mut rig, AVAILABLE);
        click(&mut rig, "Download update");
        wait_for(&mut rig, "couldn't be verified as");
        shot(&mut rig, "untrusted");
        rig.quit();

        let base = temp_dir();
        let bare = Authenticode {
            publishers: Vec::new(),
            owner: Vec::new(),
        };
        let service = Updates::new(
            &base,
            installed(&base),
            server.source.clone(),
            Box::new(bare),
        );
        let mut rig = Rig::launch_with(&base, T0, size, service);
        wait_for(&mut rig, AVAILABLE);
        click(&mut rig, AVAILABLE);
        shot(&mut rig, "no-publisher");
        rig.quit();

        let base = temp_dir();
        server.unsigned.store(true, Ordering::SeqCst);
        let mut rig = Rig::launch_with(&base, T0, size, updates(&base, &server, Ok(())));
        wait_for(&mut rig, AVAILABLE);
        click(&mut rig, AVAILABLE);
        shot(&mut rig, "not-owner-signed");
        rig.quit();

        let base = temp_dir();
        let mut rig = Rig::launch_with(&base, T0, size, stand_in(&base, &server));
        shot(&mut rig, "repair");
        rig.quit();
    }
}
