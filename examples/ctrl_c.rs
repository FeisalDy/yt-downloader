//! Presses Ctrl+C through KWin's fake input protocol. Test helper only.
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_registry::WlRegistry;
use wayland_client::{Connection, Dispatch, QueueHandle, delegate_noop};
use wayland_protocols_plasma::fake_input::client::org_kde_kwin_fake_input::OrgKdeKwinFakeInput;

const LEFT_CTRL: u32 = 29;
const C: u32 = 46;

struct State;

impl Dispatch<WlRegistry, GlobalListContents> for State {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: <WlRegistry as wayland_client::Proxy>::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
delegate_noop!(State: ignore OrgKdeKwinFakeInput);

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let conn = Connection::connect_to_env()?;
    let (globals, mut queue) = registry_queue_init::<State>(&conn)?;
    let input: OrgKdeKwinFakeInput = globals.bind(&queue.handle(), 4..=4, ())?;
    input.authenticate("yt-downloader test".into(), "press Ctrl+C".into());
    queue.roundtrip(&mut State)?;
    for (key, state) in [(LEFT_CTRL, 1), (C, 1), (C, 0), (LEFT_CTRL, 0)] {
        input.keyboard_key(key, state);
    }
    queue.roundtrip(&mut State)?;
    Ok(())
}
