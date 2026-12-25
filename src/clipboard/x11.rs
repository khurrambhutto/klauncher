//! XFixes notifications with TARGETS negotiation and bounded INCR transfers.
use super::{
    Sink,
    capture::{choose, limit},
};
use anyhow::Result;
use x11rb::{
    CURRENT_TIME, NONE,
    connection::Connection,
    protocol::{
        Event,
        xfixes::{ConnectionExt as _, SelectionEventMask},
        xproto::{
            Atom, AtomEnum, ConnectionExt as _, CreateWindowAux, EventMask, Property, WindowClass,
        },
    },
};

pub(super) fn run(sink: &Sink) -> Result<()> {
    let (conn, screen) = x11rb::connect(None)?;
    let root = conn.setup().roots[screen].root;
    let win = conn.generate_id()?;
    conn.create_window(
        0,
        win,
        root,
        0,
        0,
        1,
        1,
        0,
        WindowClass::INPUT_ONLY,
        0,
        &CreateWindowAux::new().event_mask(EventMask::PROPERTY_CHANGE),
    )?
    .check()?;
    let atom =
        |s: &str| -> Result<Atom> { Ok(conn.intern_atom(false, s.as_bytes())?.reply()?.atom) };
    let clipboard = atom("CLIPBOARD")?;
    let targets = atom("TARGETS")?;
    let property = atom("_KLAUNCHER_CAPTURE")?;
    let incr = atom("INCR")?;
    conn.xfixes_query_version(5, 0)?.reply()?;
    conn.xfixes_select_selection_input(win, clipboard, SelectionEventMask::SET_SELECTION_OWNER)?
        .check()?;
    sink.status(
        if std::env::var("XDG_SESSION_TYPE").as_deref() == Ok("wayland") {
            "XWayland · limited coverage"
        } else {
            "X11"
        },
    );
    let mut owner = NONE;
    let mut target = NONE;
    let mut mime = String::new();
    let mut chunks = None::<Vec<u8>>;
    loop {
        conn.flush()?;
        match conn.wait_for_event()? {
            Event::XfixesSelectionNotify(e) if e.selection == clipboard => {
                owner = e.owner;
                target = NONE;
                chunks = None;
                if owner != NONE && sink.active() {
                    target = targets;
                    conn.convert_selection(win, clipboard, targets, property, CURRENT_TIME)?;
                }
            }
            Event::SelectionNotify(e)
                if e.property == property && e.target == target && sink.active() =>
            {
                if conn.get_selection_owner(clipboard)?.reply()?.owner != owner {
                    continue;
                }
                if target == targets {
                    let offered = conn
                        .get_property(true, win, property, AtomEnum::ATOM, 0, 256)?
                        .reply()?;
                    if offered.bytes_after != 0 {
                        continue;
                    }
                    let Some(atoms) = offered.value32() else {
                        continue;
                    };
                    let names = atoms
                        .filter_map(|atom| {
                            let name = conn.get_atom_name(atom).ok()?.reply().ok()?.name;
                            String::from_utf8(name).ok()
                        })
                        .collect::<Vec<_>>();
                    let Some(name) = choose(&names) else { continue };
                    target = atom(name)?;
                    mime = name.to_ascii_lowercase();
                    conn.convert_selection(win, clipboard, target, property, CURRENT_TIME)?;
                } else {
                    let data = conn
                        .get_property(
                            true,
                            win,
                            property,
                            AtomEnum::ANY,
                            0,
                            (limit(&mime) / 4 + 1) as u32,
                        )?
                        .reply()?;
                    if data.type_ == incr {
                        chunks = Some(Vec::new());
                    } else if data.bytes_after == 0 && data.value.len() <= limit(&mime) {
                        sink.capture(&mime, data.value, None);
                    }
                }
            }
            Event::PropertyNotify(e)
                if e.atom == property && e.state == Property::NEW_VALUE && chunks.is_some() =>
            {
                let data = conn
                    .get_property(
                        true,
                        win,
                        property,
                        AtomEnum::ANY,
                        0,
                        (limit(&mime) / 4 + 1) as u32,
                    )?
                    .reply()?;
                let bytes = chunks.as_mut().unwrap();
                if !sink.active()
                    || data.bytes_after != 0
                    || bytes.len() + data.value.len() > limit(&mime)
                {
                    chunks = None;
                } else if data.value.is_empty() {
                    sink.capture(&mime, chunks.take().unwrap(), None);
                } else {
                    bytes.extend(data.value);
                }
            }
            _ => {}
        }
    }
}
