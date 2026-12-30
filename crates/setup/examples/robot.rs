#[path = "../tests/support/mod.rs"]
mod support;

use std::error::Error;
use std::io::{BufRead, stdin};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::thread;

use mayoli_core::{DeviceId, Event, Route, VoiceLink};
use mayoli_modules::Package;
use mayoli_setup::adult::join_as_host;
use mayoli_setup::{PORT, StaticSecret};

use support::{Flash, Toy, WIFI_PASSWORD, lock};

const QUIZ: &[u8] = include_bytes!("../../../modules/bebes-animaux/quiz.mayoli");

fn main() -> Result<(), Box<dyn Error>> {
    let mut arguments = std::env::args().skip(1);
    let home: SocketAddr = arguments
        .next()
        .unwrap_or_else(|| format!("127.0.0.1:{PORT}"))
        .parse()?;
    let mayoli_key = Package::verify(QUIZ)?.author_key();
    let flash = Arc::new(Mutex::new(Flash::default()));
    let mut toy = Toy::wake(Arc::default(), flash.clone(), home, mayoli_key)?;
    let everywhere = SocketAddr::from(([0, 0, 0, 0], home.port()));
    let mut service = Some(toy.listen(everywhere)?.0);
    println!("Robot simulé sur {home}. Mot de passe du Wi-Fi de la maison : {WIFI_PASSWORD}");
    println!(
        "Commandes : geste, ordinateur <code>, jouer, fin, accord, reset, panne, silence, coupure, retour"
    );
    for line in stdin().lock().lines() {
        let line = line?;
        let mut robot = lock(&toy.robot);
        match line.trim() {
            "geste" => {
                robot.pairing_gesture()?;
                println!(
                    "Code : {}",
                    robot.board().screen.clone().unwrap_or_default()
                );
            }
            "jouer" => {
                let host = robot.voice_host().map_or(DeviceId(0), DeviceId);
                robot.event(Event::HostReady(VoiceLink {
                    host,
                    route: Route::Lan,
                }))?;
                robot.event(Event::WakeGesture)?;
            }
            "fin" => robot.event(Event::StopGesture)?,
            "accord" => robot.withdraw_voice()?,
            "reset" => robot.reset()?,
            "panne" => lock(&flash).broken ^= true,
            "silence" => robot.board().silent ^= true,
            "coupure" => {
                drop(robot);
                service = None;
            }
            "retour" => {
                drop(robot);
                drop(service.take());
                toy = Toy::wake(Arc::default(), flash.clone(), home, mayoli_key)?;
                service = Some(toy.listen(everywhere)?.0);
            }
            other => match other.strip_prefix("ordinateur ") {
                Some(code) => {
                    let (address, code) = (format!("127.0.0.1:{}", home.port()), code.to_owned());
                    thread::spawn(move || {
                        let secret = StaticSecret::random();
                        let answer = join_as_host(&address, &secret, &code, "Ordinateur du salon");
                        println!("Ordinateur : {:?}", answer.map(|_| "autorisé"));
                    });
                }
                None => println!("Commande inconnue : {other}"),
            },
        }
    }
    Ok(())
}
