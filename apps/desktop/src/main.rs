#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::env;
use std::io;
use std::net::{Ipv4Addr, TcpListener};
use std::process::ExitCode;
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;

use mayoli_core::GameVisibility;
use mayoli_desktop::app::{Answer, Outside, app};
use mayoli_desktop::line::{Dial, Door, Place, Service};
use mayoli_desktop::target::{GAME, INTEGRATED, Input};
use mayoli_desktop::{engines, session};
use mayoli_host::Error;
use mayoli_host::link::{PublicKey, StaticSecret};
use mayoli_modules::Package;
use robius_authentication::{AndroidText, Context, PolicyBuilder, Text, WindowsText};
use rune::credentials::Credentials;

const POLKIT_ACTION: &str = "ch.creolabs.mayoli.settings";

fn authenticate(answer: Answer) {
    let answer = Mutex::new(Some(answer));
    let once = Arc::new(move |approved| {
        if let Some(answer) = answer.lock().ok().and_then(|mut answer| answer.take()) {
            thread::spawn(move || answer(approved));
        }
    });
    let reply = once.clone();
    let text = Text {
        android: AndroidText {
            title: "Mayoli",
            subtitle: None,
            description: None,
        },
        apple: "ouvrir les réglages de l’adulte",
        windows: WindowsText::new_truncated("Mayoli", "Ouvrir les réglages de l’adulte"),
    };
    let asked = PolicyBuilder::new()
        .action_ids([POLKIT_ACTION])
        .build()
        .is_some_and(|policy| {
            Context::new(())
                .authenticate(text, &policy, move |result| reply(result.is_ok()))
                .is_ok()
        });
    if !asked {
        once(false);
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let game = Package::verify(GAME).map_err(|error| format!("{error:?}"))?;
    let fingerprint = game.fingerprint();
    let service = Arc::new(Service {
        engines: OnceLock::new(),
        game,
    });
    let loading = service.clone();
    thread::spawn(move || {
        loading.engines.get_or_init(|| {
            let program = env::current_exe().map_err(|_| Error::Engine)?;
            let programs = program.parent().ok_or(Error::Engine)?;
            let home = env::home_dir().ok_or(Error::InvalidModel)?;
            engines::load(programs, &home.join(engines::MODELS))
        });
    });
    let (host, target) = (StaticSecret::random(), StaticSecret::random());
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let integrated = Dial {
        place: Place::ThisComputer(listener.local_addr()?),
        link: INTEGRATED,
        secret: target.clone(),
        host: PublicKey::from(&host),
        game: fingerprint,
    };
    let open_door = move |door: Door| -> io::Result<_> { door.open(service.clone()) };
    let _integrated_door = open_door(Door {
        listener,
        link: INTEGRATED,
        secret: host,
        target: PublicKey::from(&target),
    })?;
    let (inputs, inbox) = channel();
    let app = app(Outside {
        inputs: inputs.clone(),
        integrated,
        open_door: Box::new(open_door),
        authenticate,
        store: Credentials::system(),
    });
    let session = session::start(app.handle(), inputs.clone(), inbox);
    let ran = app.try_run();
    drop(inputs.send(Input::Visibility(GameVisibility::Closed)));
    session
        .join()
        .map_err(|_| "session")?
        .map_err(|error| format!("{error:?}"))?;
    Ok(ran?)
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
