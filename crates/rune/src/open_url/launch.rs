//! A live Wayland toplevel asks for one activation token per link. Like Electron's
//! `shell/common/platform_util_linux.cc` (used by OpenCode's `packages/desktop/src/main/files/index.ts`),
//! hand it to `xdg-open` in the child's environment; changing the app environment races other launches.

use winit::event_loop::AsyncRequestSerial;

use super::{Link, Opened, open_xdg};
use crate::{WindowHandle, runtime::RuntimeCore};

#[derive(Default)]
pub(crate) enum Launcher {
    #[default]
    Direct,
    Wayland { source: WindowHandle, pending: Vec<(AsyncRequestSerial, Link)> },
}

impl Launcher {
    pub(crate) fn wayland(source: WindowHandle) -> Self {
        Self::Wayland { source, pending: Vec::new() }
    }

    /// The links that didn't get a token request still go through the ordinary opener.
    pub(super) fn request(&mut self, links: Vec<Link>) -> Vec<Link> {
        let Self::Wayland { source, pending } = self else { return links };
        let mut direct = Vec::new();
        for link in links {
            if let Some(serial) = source.request_launch_token() {
                pending.push((serial, link));
            } else {
                direct.push(link);
            }
        }
        direct
    }
}

impl RuntimeCore {
    /// True only when the host needs a turn to deliver an `open_url_then` callback.
    pub(crate) fn launch_token_done(&mut self, serial: AsyncRequestSerial, token: &str) -> bool {
        let Launcher::Wayland { pending, .. } = &mut self.host.link_launcher else { return false };
        let Some(index) = pending.iter().position(|(waiting, _)| *waiting == serial) else { return false };
        let (_, link) = pending.remove(index);
        self.launch_link(link, Some(token).filter(|t| !t.is_empty()))
    }

    /// Destroying the source window can prevent winit from delivering its token reply.
    pub(crate) fn finish_launches_without_token(&mut self) {
        if let Launcher::Wayland { pending, .. } = &mut self.host.link_launcher {
            for (_, link) in std::mem::take(pending) {
                self.launch_link(link, None);
            }
        }
    }

    fn launch_link(&mut self, link: Link, token: Option<&str>) -> bool {
        let result = open_xdg(&link.url, token);
        if let Err(e) = &result { eprintln!("rune: open_url({}): {e}", link.url); }
        let Some(f) = link.opened.as_ref().and_then(Opened::take) else { return false };
        self.url_opened(f, result);
        true
    }
}
