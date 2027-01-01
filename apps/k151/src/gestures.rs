#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Controls {
    pub head: bool,
    pub screen: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gesture {
    Wake,
    Stop,
    Withdraw,
    Pair,
    AskReset,
    ConfirmReset,
    CancelReset,
}

const SHORTEST_TOUCH_MS: u64 = 40;
const STOP_MS: u64 = 1_000;
const WITHDRAW_MS: u64 = 2_000;
const ASK_RESET_MS: u64 = 10_000;
const CONFIRM_RESET_MS: u64 = 3_000;
const QUESTION_MS: u64 = 10_000;

#[derive(Default)]
enum Touch {
    #[default]
    Up,
    Head(u64),
    Screen(u64),
    Both {
        since: u64,
        stopped: bool,
    },
    Spent,
}

#[derive(Default)]
pub struct Gestures {
    touch: Touch,
    question_until: Option<u64>,
}

impl Gestures {
    pub fn update(&mut self, now: u64, controls: Controls) -> Option<Gesture> {
        match self.question_until {
            Some(until) => self.answer(now, controls, until),
            None => self.recognize(now, controls),
        }
    }

    pub fn ask(&mut self, now: u64) {
        self.question_until = Some(now + QUESTION_MS);
        self.touch = Touch::Spent;
    }

    fn recognize(&mut self, now: u64, Controls { head, screen }: Controls) -> Option<Gesture> {
        let held = |since: u64| now.saturating_sub(since);
        match self.touch {
            Touch::Head(since) if held(since) >= STOP_MS => self.spend(Gesture::Stop),
            Touch::Screen(since) if screen && !head && held(since) >= WITHDRAW_MS => {
                self.spend(Gesture::Withdraw)
            }
            Touch::Up | Touch::Head(_) | Touch::Screen(_) if head && screen => {
                self.touch = Touch::Both {
                    since: now,
                    stopped: false,
                };
                None
            }
            Touch::Up => {
                if head {
                    self.touch = Touch::Head(now);
                } else if screen {
                    self.touch = Touch::Screen(now);
                }
                None
            }
            Touch::Head(since) if !head => {
                self.touch = Touch::Up;
                (held(since) >= SHORTEST_TOUCH_MS).then_some(Gesture::Wake)
            }
            Touch::Screen(_) if !screen => {
                self.touch = Touch::Up;
                None
            }
            Touch::Both { since, .. } if head && screen && held(since) >= ASK_RESET_MS => {
                self.spend(Gesture::AskReset)
            }
            Touch::Both {
                since,
                stopped: false,
            } if held(since) >= STOP_MS => {
                self.touch = Touch::Both {
                    since,
                    stopped: true,
                };
                Some(Gesture::Stop)
            }
            Touch::Both { since, stopped } if !(head && screen) => {
                self.touch = Touch::Spent;
                (!stopped && held(since) >= SHORTEST_TOUCH_MS).then_some(Gesture::Pair)
            }
            Touch::Spent if !(head || screen) => {
                self.touch = Touch::Up;
                None
            }
            _ => None,
        }
    }

    fn answer(
        &mut self,
        now: u64,
        Controls { head, screen }: Controls,
        until: u64,
    ) -> Option<Gesture> {
        if now >= until {
            return self.close_question(Gesture::CancelReset);
        }
        match self.touch {
            Touch::Spent if head || screen => {}
            Touch::Spent => self.touch = Touch::Up,
            Touch::Both { since, .. } if head && screen => {
                if now.saturating_sub(since) >= CONFIRM_RESET_MS {
                    return self.close_question(Gesture::ConfirmReset);
                }
            }
            Touch::Both { .. } => return self.close_question(Gesture::CancelReset),
            _ if head && screen => {
                self.touch = Touch::Both {
                    since: now,
                    stopped: true,
                };
            }
            _ => {}
        }
        None
    }

    fn close_question(&mut self, answer: Gesture) -> Option<Gesture> {
        self.question_until = None;
        self.spend(answer)
    }

    fn spend(&mut self, gesture: Gesture) -> Option<Gesture> {
        self.touch = Touch::Spent;
        Some(gesture)
    }
}
