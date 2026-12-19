use super::Sample;
use x11rb::{
    connection::Connection,
    protocol::{
        screensaver,
        xproto::{AtomEnum, ConnectionExt},
    },
};

pub fn sample() -> Result<Sample, Box<dyn std::error::Error>> {
    let (c, screen) = x11rb::connect(None)?;
    let root = c.setup().roots[screen].root;
    let info = screensaver::query_info(&c, root)?.reply()?;
    if info.state == u8::from(screensaver::State::ON) {
        return Ok(Sample::Locked);
    }
    let property = |window: u32,
                    name: &[u8],
                    kind: AtomEnum|
     -> Result<Option<u32>, Box<dyn std::error::Error>> {
        let atom = c.intern_atom(true, name)?.reply()?.atom;
        if atom == 0 {
            return Ok(None);
        }
        let reply = c.get_property(false, window, atom, kind, 0, 1)?.reply();
        Ok(reply.ok().and_then(|r| r.value32()?.next()))
    };
    let Some(window) = property(root, b"_NET_ACTIVE_WINDOW", AtomEnum::WINDOW)?.filter(|w| *w != 0)
    else {
        return Ok(Sample::Unknown);
    };
    let Some(pid) = property(window, b"_NET_WM_PID", AtomEnum::CARDINAL)? else {
        return Ok(Sample::Unknown);
    };
    let Ok(path) = std::fs::read_link(format!("/proc/{pid}/exe")) else {
        return Ok(Sample::Unknown);
    };
    Ok(match path.file_name().and_then(|n| n.to_str()) {
        Some(name) => Sample::App(name.into(), info.ms_since_user_input.into()),
        None => Sample::Unknown,
    })
}
