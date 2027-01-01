#[path = "../tests/support/mod.rs"]
mod support;

use std::error::Error;
use std::fs;
use std::io::{BufRead, stdin};
use std::net::{SocketAddr, TcpListener};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use mayoli_core::{DeviceId, Event, Route, SpokenPrompt, VoiceLink, quiz_entry, reply_text};
use mayoli_modules::Package;
use mayoli_setup::adult::join_as_host;
use mayoli_setup::robot::{Board, Robot};
use mayoli_setup::{PORT, StaticSecret};

use support::{Bench, Flash, Toy, VoiceDoor, WIFI_PASSWORD, lock, say};

const QUIZ: &[u8] = include_bytes!("../../../modules/bebes-animaux/quiz.mayoli");

const VOICES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/voices");

fn speak(robot: &mut Robot<Bench>, phrase: &str) -> Result<(), Box<dyn Error>> {
    let sound = fs::read(format!("{VOICES}/{phrase}.pcm"))?;
    let samples = sound
        .chunks_exact(2)
        .map(|bytes| i16::from_le_bytes([bytes[0], bytes[1]]));
    Ok(say(robot, samples.collect())?)
}

fn follow(toy: &Toy) {
    let robot = Arc::downgrade(&toy.robot);
    thread::spawn(move || {
        let mut last = None;
        while let Some(robot) = robot.upgrade() {
            let mut robot = lock(&robot);
            let now_ms = robot.board().now_ms();
            let state = robot.playing_slot().map(|slot| slot.snapshot());
            let said = std::mem::take(&mut robot.board().said);
            drop(robot);
            for prompt in said {
                match prompt {
                    SpokenPrompt::Reply(reply) => {
                        println!("Mayoli : {}", reply_text(reply).unwrap_or("?"));
                    }
                    SpokenPrompt::ScoreAndOfferReplay { score, total } => {
                        println!("Mayoli : {score} sur {total}. On rejoue ?");
                    }
                }
            }
            if let Some(s) = state.filter(|_| state != last) {
                let entry = s.current_question.and_then(quiz_entry);
                println!(
                    "[{now_ms} ms] {:?}, {:?}, question {}/{} ({}), erreurs {}, indices {}, points {}, micro {:?}, hôte {}",
                    s.phase,
                    s.stage,
                    s.question_index + 1,
                    s.total_questions,
                    entry.map_or("aucune", |entry| entry.expected_baby),
                    s.attempts_used,
                    s.hints_used,
                    s.score,
                    s.mic,
                    s.connected.map_or("absent", |_| "présent"),
                );
            }
            last = state;
            thread::sleep(Duration::from_millis(20));
        }
    });
}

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
    let voice = SocketAddr::from(([0, 0, 0, 0], home.port() - 1));
    let open = |toy: &Toy| -> std::io::Result<_> {
        let door = VoiceDoor::open(toy.robot.clone(), TcpListener::bind(voice)?)?;
        Ok((toy.listen(everywhere)?.0, door))
    };
    let mut doors = Some(open(&toy)?);
    follow(&toy);
    println!("Robot simulé sur {home}. Mot de passe du Wi-Fi de la maison : {WIFI_PASSWORD}");
    println!(
        "Commandes : geste, ordinateur <code>, présence, jouer, dire <enregistrement>, fin, accord, reset, panne, silence, coupure, retour"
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
            "présence" => {
                let host = robot.voice_host().map_or(DeviceId(0), DeviceId);
                robot.event(Event::HostReady(VoiceLink {
                    host,
                    route: Route::Lan,
                }))?;
            }
            "jouer" => robot.event(Event::WakeGesture)?,
            "fin" => robot.event(Event::StopGesture)?,
            "accord" => robot.withdraw_voice()?,
            "reset" => robot.reset()?,
            "panne" => lock(&flash).broken ^= true,
            "silence" => robot.board().silent ^= true,
            "coupure" => {
                drop(robot);
                doors = None;
            }
            "retour" => {
                drop(robot);
                drop(doors.take());
                toy = Toy::wake(Arc::default(), flash.clone(), home, mayoli_key)?;
                doors = Some(open(&toy)?);
                follow(&toy);
            }
            other => match other.split_once(' ') {
                Some(("dire", phrase)) => {
                    if let Err(error) = speak(&mut robot, phrase) {
                        println!("{phrase} : {error}");
                    }
                }
                Some(("ordinateur", code)) => {
                    let (address, code) = (format!("127.0.0.1:{}", home.port()), code.to_owned());
                    thread::spawn(move || {
                        let secret = StaticSecret::random();
                        let answer = join_as_host(&address, &secret, &code, "Ordinateur du salon");
                        println!("Ordinateur : {:?}", answer.map(|_| "autorisé"));
                    });
                }
                _ => println!("Commande inconnue : {other}"),
            },
        }
    }
    Ok(())
}
