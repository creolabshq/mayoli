use mayoli_core::{
    Access, AccessEvent, CodeId, Configuration, DeviceId, Event, Reauthenticated, Route, VoiceLink,
};

pub const CONTROLLER: DeviceId = DeviceId(1);
pub const LAN: VoiceLink = VoiceLink {
    host: CONTROLLER,
    route: Route::Lan,
};
pub const TAILSCALE: VoiceLink = VoiceLink {
    route: Route::Tailscale,
    ..LAN
};

pub fn configure(by: DeviceId, change: Configuration) -> Event {
    Event::Access(AccessEvent::Configure {
        by: Reauthenticated(by),
        change,
    })
}

pub fn pair_and_select(host: DeviceId) -> [Event; 3] {
    let code = CodeId(2);
    [
        Event::Access(AccessEvent::PairingGesture(code)),
        Event::Access(AccessEvent::PairController {
            device: CONTROLLER,
            code,
            approved_by: None,
        }),
        configure(CONTROLLER, Configuration::SelectHost(host)),
    ]
}

pub fn grant(access: &Access, by: DeviceId, link: VoiceLink) -> Event {
    configure(
        by,
        Configuration::Authorize {
            link,
            revision: access.revision(),
        },
    )
}
