#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::env;
use std::hash::{BuildHasher, RandomState};
use std::io;
use std::net::{Ipv4Addr, TcpListener};
use std::process::ExitCode;
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::thread;

use mayoli_core::{DrawStrategy, GameVisibility};
use mayoli_desktop::app::{Answer, Outside, app};
use mayoli_desktop::engines::{self, Engines, Models};
use mayoli_desktop::library::{self, Library};
use mayoli_desktop::line::{Dial, Door, Place, Service, attend};
use mayoli_desktop::session;
use mayoli_desktop::target::{INTEGRATED, Input};
use mayoli_host::link::{PublicKey, StaticSecret};
use mayoli_host::{Error, models};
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
        apple: "changer les réglages de l’adulte",
        windows: WindowsText::new_truncated("Mayoli", "Changer les réglages de l’adulte"),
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
    let home = env::home_dir().ok_or("home")?;
    let models = Models {
        folder: home.join(engines::MODELS),
        needed: &[models::WHISPER, models::SILERO, models::LUTH],
    };
    let library = Arc::new(Library::open(home.join(library::FOLDER), library::RECALLS)?);
    let shelf = library.shelf(DrawStrategy::Seeded(RandomState::new().hash_one(0)))?;
    let service = Arc::new(Service::<_, _>::new(library.clone()));
    let (loading, folder) = (service.clone(), models.folder.clone());
    let load_engines = move || {
        loading.load(|| -> Result<Engines, Error> {
            let program = env::current_exe().map_err(|_| Error::Engine)?;
            engines::load(program.parent().ok_or(Error::Engine)?, &folder)
        })
    };
    let (host, target) = (StaticSecret::random(), StaticSecret::random());
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let integrated = Dial {
        place: Place::ThisComputer(listener.local_addr()?),
        link: INTEGRATED,
        secret: target.clone(),
        host: PublicKey::from(&host),
    };
    let visiting = service.clone();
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
        attend: Box::new(move |contact, secret, heard| {
            attend(contact, secret, visiting.clone(), heard)
        }),
        locate: Box::new(|address| {
            let name = address.split_once(':').map_or(address, |(name, _)| name);
            Place::Other(name.to_owned())
        }),
        authenticate,
        store: Credentials::system(),
        library: library.clone(),
        models,
        load_engines: Arc::new(load_engines),
    });
    let session = session::start(app.handle(), inputs.clone(), inbox, library, shelf);
    let ran = app.try_run();
    drop(inputs.send(Input::Visibility(GameVisibility::Closed)));
    session.join().map_err(|_| "session")?;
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
