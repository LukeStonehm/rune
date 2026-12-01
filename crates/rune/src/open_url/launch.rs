//! Pass each activation token in the opener's environment; changing Rune's environment races other launches.

use std::collections::VecDeque;
use winit::event_loop::AsyncRequestSerial;

use super::{Link, Opened, open_xdg};
use crate::{WindowHandle, runtime::RuntimeCore};
use crate::time::Instant;

pub(crate) struct PendingLaunch {
    serial: AsyncRequestSerial,
    deadline: Instant,
    link: Link,
}

#[derive(Default)]
pub(crate) enum Launcher {
    #[default]
    Direct,
    Wayland { source: WindowHandle, pending: VecDeque<PendingLaunch> },
}

impl Launcher {
    pub(crate) fn wayland(source: WindowHandle) -> Self {
        Self::Wayland { source, pending: VecDeque::new() }
    }

    pub(crate) fn deadline(&self) -> Option<Instant> {
        let Self::Wayland { pending, .. } = self else { return None };
        pending.front().map(|launch| launch.deadline)
    }

    /// The links that didn't get a token request still go through the ordinary opener.
    pub(super) fn request(&mut self, links: Vec<Link>) -> Vec<Link> {
        let Self::Wayland { source, pending } = self else { return links };
        let mut direct = Vec::new();
        for link in links {
            if let Some(serial) = source.request_launch_token() {
                let deadline = crate::time::now() + crate::platform::wayland::activation::TOKEN_TIMEOUT;
                pending.push_back(PendingLaunch { serial, deadline, link });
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
        let Some(index) = pending.iter().position(|launch| launch.serial == serial) else { return false };
        let launch = pending.remove(index).unwrap();
        self.launch_link(launch.link, Some(token).filter(|t| !t.is_empty()))
    }

    pub(crate) fn expire_launches(&mut self, now: Instant) -> bool {
        let mut callback_queued = false;
        while let Launcher::Wayland { pending, .. } = &mut self.host.link_launcher
            && let Some(launch) = pending.pop_front_if(|launch| launch.deadline <= now)
        {
            callback_queued |= self.launch_link(launch.link, None);
        }
        callback_queued
    }

    /// Destroying the source window can prevent winit from delivering its token reply.
    pub(crate) fn finish_launches_without_token(&mut self) {
        if let Launcher::Wayland { pending, .. } = &mut self.host.link_launcher {
            for launch in std::mem::take(pending) {
                self.launch_link(launch.link, None);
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
