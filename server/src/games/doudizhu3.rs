use rand::Rng;
use rand::seq::SliceRandom;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::games::{Game, GameError, GameEvent, GameOutcome, Phase, Seat, Viewer};

const NUM_SEATS: usize = 3;
const CARDS_PER_HAND: usize = 17;
const KITTY_SIZE: usize = 3;
const MAX_ALL_PASS_ROUNDS: u8 = 3;

const RANK_MIN: u8 = 3;
const RANK_ACE: u8 = 14;
const RANK_TWO: u8 = 15;
const RANK_SMALL_JOKER: u8 = 16;
const RANK_BIG_JOKER: u8 = 17;

/// Suit of a playing card in Doudizhu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Suit {
    Spade,
    Heart,
    Club,
    Diamond,
    JokerSmall,
    JokerBig,
}

/// A single playing card with unique deck ID, rank (`3..=17`), and suit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Card {
    pub id: u8,
    pub rank: u8,
    pub suit: Suit,
}

/// Sub-stage within a 3-player Doudizhu hand.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    Bidding,
    Doubling,
    Redoubling,
    Playing,
    Finished,
}

/// Official 2016 National Sports Administration 3-player Doudizhu patterns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pattern3 {
    Rocket,
    Bomb { rank: u8 },
    Single { rank: u8 },
    Pair { rank: u8 },
    Triple { rank: u8 },
    TripleSingle { rank: u8 },
    TriplePair { rank: u8 },
    Straight { high_rank: u8, len: u8 },
    ConsecutivePairs { high_rank: u8, pairs: u8 },
    Airplane { high_rank: u8, triples: u8 },
    AirplaneSingles { high_rank: u8, triples: u8 },
    AirplanePairs { high_rank: u8, triples: u8 },
    FourTwoSingles { rank: u8 },
    FourTwoPairs { rank: u8 },
}

impl Pattern3 {
    /// Wire-format pattern identifier.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Rocket => "rocket",
            Self::Bomb { .. } => "bomb",
            Self::Single { .. } => "single",
            Self::Pair { .. } => "pair",
            Self::Triple { .. } => "triple",
            Self::TripleSingle { .. } => "triple_single",
            Self::TriplePair { .. } => "triple_pair",
            Self::Straight { .. } => "straight",
            Self::ConsecutivePairs { .. } => "consecutive_pairs",
            Self::Airplane { .. } => "airplane",
            Self::AirplaneSingles { .. } => "airplane_singles",
            Self::AirplanePairs { .. } => "airplane_pairs",
            Self::FourTwoSingles { .. } => "four_two_singles",
            Self::FourTwoPairs { .. } => "four_two_pairs",
        }
    }

    /// Primary rank used for comparison.
    pub fn main_rank(self) -> u8 {
        match self {
            Self::Rocket => RANK_BIG_JOKER,
            Self::Bomb { rank }
            | Self::Single { rank }
            | Self::Pair { rank }
            | Self::Triple { rank }
            | Self::TripleSingle { rank }
            | Self::TriplePair { rank }
            | Self::FourTwoSingles { rank }
            | Self::FourTwoPairs { rank } => rank,
            Self::Straight { high_rank, .. }
            | Self::ConsecutivePairs { high_rank, .. }
            | Self::Airplane { high_rank, .. }
            | Self::AirplaneSingles { high_rank, .. }
            | Self::AirplanePairs { high_rank, .. } => high_rank,
        }
    }

    /// Returns `true` if `self` legally beats `prev`.
    pub fn beats(self, prev: Self) -> bool {
        match (self, prev) {
            (Self::Rocket, _) => true,
            (_, Self::Rocket) => false,
            (Self::Bomb { rank: a }, Self::Bomb { rank: b }) => a > b,
            (Self::Bomb { .. }, _) => true,
            (_, Self::Bomb { .. }) => false,
            (Self::Single { rank: a }, Self::Single { rank: b }) => a > b,
            (Self::Pair { rank: a }, Self::Pair { rank: b }) => a > b,
            (Self::Triple { rank: a }, Self::Triple { rank: b }) => a > b,
            (Self::TripleSingle { rank: a }, Self::TripleSingle { rank: b }) => a > b,
            (Self::TriplePair { rank: a }, Self::TriplePair { rank: b }) => a > b,
            (
                Self::Straight {
                    high_rank: a,
                    len: la,
                },
                Self::Straight {
                    high_rank: b,
                    len: lb,
                },
            ) => la == lb && a > b,
            (
                Self::ConsecutivePairs {
                    high_rank: a,
                    pairs: pa,
                },
                Self::ConsecutivePairs {
                    high_rank: b,
                    pairs: pb,
                },
            ) => pa == pb && a > b,
            (
                Self::Airplane {
                    high_rank: a,
                    triples: ta,
                },
                Self::Airplane {
                    high_rank: b,
                    triples: tb,
                },
            ) => ta == tb && a > b,
            (
                Self::AirplaneSingles {
                    high_rank: a,
                    triples: ta,
                },
                Self::AirplaneSingles {
                    high_rank: b,
                    triples: tb,
                },
            ) => ta == tb && a > b,
            (
                Self::AirplanePairs {
                    high_rank: a,
                    triples: ta,
                },
                Self::AirplanePairs {
                    high_rank: b,
                    triples: tb,
                },
            ) => ta == tb && a > b,
            (Self::FourTwoSingles { rank: a }, Self::FourTwoSingles { rank: b }) => a > b,
            (Self::FourTwoPairs { rank: a }, Self::FourTwoPairs { rank: b }) => a > b,
            _ => false,
        }
    }
}

/// Last winning play on the table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayRecord {
    pub seat: Seat,
    pub cards: Vec<Card>,
    pub pattern: String,
    pub main_rank: u8,
}

/// Most recent visible action for a seat in the current trick.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TablePlay {
    pub passed: bool,
    pub cards: Vec<Card>,
    pub pattern: Option<String>,
}

/// Actions accepted by the 3-player Doudizhu engine.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Doudizhu3Action {
    Bid { score: u8 },
    Double { double: bool },
    Play { card_ids: Vec<u8> },
    Pass,
}

/// Filtered per-viewer snapshot matching `docs/GAME_PROTOCOL_CONTRACT.md` section 3.
#[derive(Debug, Clone, Serialize)]
pub struct Doudizhu3View {
    pub variant: &'static str,
    pub stage: Stage,
    pub current_turn: Option<Seat>,
    pub my_seat: Option<Seat>,
    pub my_hand: Option<Vec<Card>>,
    pub hand_counts: Vec<usize>,
    pub landlord: Option<Seat>,
    pub highest_bid: u8,
    pub bids: Vec<Option<u8>>,
    pub doubled: Vec<Option<bool>>,
    pub kitty: Option<Vec<Card>>,
    pub last_play: Option<PlayRecord>,
    pub table_plays: Vec<Option<TablePlay>>,
    pub can_pass: bool,
    pub multiplier: i32,
    pub bomb_count: u32,
    pub revealed_hands: Option<Vec<Vec<Card>>>,
    pub phase: Phase,
    pub outcome: Option<GameOutcome>,
}

#[derive(Debug, Clone)]
struct ActivePlay {
    record: PlayRecord,
    pattern: Pattern3,
}

/// 3-player Doudizhu game state (2016 National Sports Administration Standard).
#[derive(Debug, Clone)]
pub struct Doudizhu3Game {
    stage: Stage,
    hands: [Vec<Card>; NUM_SEATS],
    kitty: Vec<Card>,
    kitty_revealed: bool,
    bid_start_seat: Seat,
    current_turn: Option<Seat>,
    landlord: Option<Seat>,
    highest_bid: u8,
    highest_bidder: Option<Seat>,
    bids: [Option<u8>; NUM_SEATS],
    bid_turns_taken: usize,
    all_pass_rounds: u8,
    doubled: [Option<bool>; NUM_SEATS],
    last_play: Option<ActivePlay>,
    table_plays: [Option<TablePlay>; NUM_SEATS],
    consecutive_passes: usize,
    plays_count: [u32; NUM_SEATS],
    bomb_count: u32,
    rocket_count: u32,
    spring: bool,
    anti_spring: bool,
    outcome: Option<GameOutcome>,
}

impl Default for Doudizhu3Game {
    fn default() -> Self {
        Self::new()
    }
}

impl Doudizhu3Game {
    /// Creates a new shuffled 3-player Doudizhu game with a random starting bidder.
    pub fn new() -> Self {
        let mut rng = rand::thread_rng();
        let start_seat = rng.gen_range(0..NUM_SEATS);
        let (hands, kitty) = deal_shuffled(&mut rng);
        Self::from_deal(hands, kitty, start_seat)
    }

    /// Creates a game from an explicit deal and starting seat (primarily for deterministic testing).
    pub fn from_deal(mut hands: [Vec<Card>; NUM_SEATS], mut kitty: Vec<Card>, start_seat: Seat) -> Self {
        for hand in &mut hands {
            sort_cards(hand);
        }
        sort_cards(&mut kitty);
        let start = start_seat % NUM_SEATS;
        Self {
            stage: Stage::Bidding,
            hands,
            kitty,
            kitty_revealed: false,
            bid_start_seat: start,
            current_turn: Some(start),
            landlord: None,
            highest_bid: 0,
            highest_bidder: None,
            bids: [None; NUM_SEATS],
            bid_turns_taken: 0,
            all_pass_rounds: 0,
            doubled: [None; NUM_SEATS],
            last_play: None,
            table_plays: [None, None, None],
            consecutive_passes: 0,
            plays_count: [0; NUM_SEATS],
            bomb_count: 0,
            rocket_count: 0,
            spring: false,
            anti_spring: false,
            outcome: None,
        }
    }

    fn handle_bid(&mut self, seat: Seat, score: u8) -> Result<Vec<GameEvent>, GameError> {
        if score > 3 {
            return Err(GameError::IllegalMove("bid score must be 0, 1, 2, or 3".into()));
        }
        if score > 0 && score <= self.highest_bid {
            return Err(GameError::IllegalMove(format!(
                "bid {score} must be higher than current highest bid {}",
                self.highest_bid
            )));
        }

        self.bids[seat] = Some(score);
        self.bid_turns_taken += 1;
        if score > self.highest_bid {
            self.highest_bid = score;
            self.highest_bidder = Some(seat);
        }

        let mut events = vec![GameEvent {
            kind: "bid".into(),
            payload: json!({
                "seat": seat,
                "score": score,
                "highest_bid": self.highest_bid,
            }),
        }];

        if score == 3 {
            self.assign_landlord(seat, 3, &mut events);
            return Ok(events);
        }

        if self.bid_turns_taken == NUM_SEATS {
            if let Some(ll) = self.highest_bidder {
                self.assign_landlord(ll, self.highest_bid, &mut events);
            } else {
                self.all_pass_rounds += 1;
                if self.all_pass_rounds >= MAX_ALL_PASS_ROUNDS {
                    // Fallback after 3 all-pass rounds: assign seat 0 at 1 point to prevent soft-lock.
                    self.bids[0] = Some(1);
                    self.assign_landlord(0, 1, &mut events);
                } else {
                    self.redeal(&mut events);
                }
            }
        } else {
            self.current_turn = Some((seat + 1) % NUM_SEATS);
        }

        Ok(events)
    }

    fn assign_landlord(&mut self, landlord: Seat, bid_score: u8, events: &mut Vec<GameEvent>) {
        self.landlord = Some(landlord);
        self.highest_bid = bid_score;
        self.stage = Stage::Doubling;
        let first_defender = (landlord + 1) % NUM_SEATS;
        self.current_turn = Some(first_defender);
        events.push(GameEvent {
            kind: "landlord_assigned".into(),
            payload: json!({
                "landlord": landlord,
                "bid_score": bid_score,
                "next_stage": "doubling",
            }),
        });
    }

    fn redeal(&mut self, events: &mut Vec<GameEvent>) {
        let mut rng = rand::thread_rng();
        let (mut hands, mut kitty) = deal_shuffled(&mut rng);
        for hand in &mut hands {
            sort_cards(hand);
        }
        sort_cards(&mut kitty);

        self.hands = hands;
        self.kitty = kitty;
        self.kitty_revealed = false;
        self.bid_start_seat = (self.bid_start_seat + 1) % NUM_SEATS;
        self.current_turn = Some(self.bid_start_seat);
        self.landlord = None;
        self.highest_bid = 0;
        self.highest_bidder = None;
        self.bids = [None; NUM_SEATS];
        self.bid_turns_taken = 0;
        self.doubled = [None; NUM_SEATS];

        events.push(GameEvent {
            kind: "redeal".into(),
            payload: json!({
                "round": self.all_pass_rounds + 1,
                "starting_seat": self.bid_start_seat,
            }),
        });
    }

    fn handle_double(&mut self, seat: Seat, double: bool) -> Result<Vec<GameEvent>, GameError> {
        let landlord = self
            .landlord
            .ok_or_else(|| GameError::InvalidPhase("landlord not determined".into()))?;
        let d1 = (landlord + 1) % NUM_SEATS;
        let d2 = (landlord + 2) % NUM_SEATS;

        self.doubled[seat] = Some(double);
        let mut events = vec![GameEvent {
            kind: if self.stage == Stage::Redoubling {
                "redouble".into()
            } else {
                "double".into()
            },
            payload: json!({
                "seat": seat,
                "double": double,
            }),
        }];

        match self.stage {
            Stage::Doubling => {
                if seat == d1 {
                    self.current_turn = Some(d2);
                } else {
                    let any_defender_doubled =
                        self.doubled[d1].unwrap_or(false) || self.doubled[d2].unwrap_or(false);
                    if any_defender_doubled {
                        self.stage = Stage::Redoubling;
                        self.current_turn = Some(landlord);
                    } else {
                        self.reveal_kitty_and_start_playing(landlord, &mut events);
                    }
                }
            }
            Stage::Redoubling => {
                self.reveal_kitty_and_start_playing(landlord, &mut events);
            }
            _ => {
                return Err(GameError::InvalidPhase(
                    "doubling only allowed in doubling/redoubling stage".into(),
                ));
            }
        }

        Ok(events)
    }

    fn reveal_kitty_and_start_playing(&mut self, landlord: Seat, events: &mut Vec<GameEvent>) {
        self.kitty_revealed = true;
        self.hands[landlord].extend_from_slice(&self.kitty);
        sort_cards(&mut self.hands[landlord]);
        self.stage = Stage::Playing;
        self.current_turn = Some(landlord);

        events.push(GameEvent {
            kind: "kitty_revealed".into(),
            payload: json!({
                "landlord": landlord,
                "kitty": self.kitty,
            }),
        });
    }

    fn handle_play(&mut self, seat: Seat, card_ids: &[u8]) -> Result<Vec<GameEvent>, GameError> {
        if card_ids.is_empty() {
            return Err(GameError::IllegalMove("must play at least one card".into()));
        }

        // Reject duplicate IDs and collect matching cards from the player's hand.
        let mut seen = [false; 54];
        let mut played = Vec::with_capacity(card_ids.len());
        for &id in card_ids {
            let idx = usize::from(id);
            if idx >= seen.len() {
                return Err(GameError::IllegalMove(format!("invalid card id {id}")));
            }
            if seen[idx] {
                return Err(GameError::IllegalMove(format!("duplicate card id {id}")));
            }
            seen[idx] = true;

            let card = self.hands[seat]
                .iter()
                .copied()
                .find(|c| c.id == id)
                .ok_or_else(|| {
                    GameError::IllegalMove(format!("card id {id} is not in seat {seat}'s hand"))
                })?;
            played.push(card);
        }

        sort_cards(&mut played);
        let pattern = classify_pattern3(&played)?;

        if let Some(ref prev) = self.last_play
            && !pattern.beats(prev.pattern)
        {
            return Err(GameError::IllegalMove(
                "played cards do not beat the current trick".into(),
            ));
        }

        if self.last_play.is_none() {
            self.table_plays = [None, None, None];
        }

        self.hands[seat].retain(|c| !seen[usize::from(c.id)]);
        self.plays_count[seat] += 1;
        match pattern {
            Pattern3::Rocket => self.rocket_count += 1,
            Pattern3::Bomb { .. } => self.bomb_count += 1,
            _ => {}
        }

        let record = PlayRecord {
            seat,
            cards: played.clone(),
            pattern: pattern.as_str().into(),
            main_rank: pattern.main_rank(),
        };
        self.last_play = Some(ActivePlay {
            record: record.clone(),
            pattern,
        });
        self.consecutive_passes = 0;
        self.table_plays[seat] = Some(TablePlay {
            passed: false,
            cards: played,
            pattern: Some(record.pattern.clone()),
        });

        let mut events = vec![GameEvent {
            kind: "play".into(),
            payload: json!({
                "seat": seat,
                "cards": record.cards,
                "pattern": record.pattern,
                "main_rank": record.main_rank,
                "remaining": self.hands[seat].len(),
            }),
        }];

        if self.hands[seat].is_empty() {
            self.finish_game(seat, &mut events);
        } else {
            self.current_turn = Some((seat + 1) % NUM_SEATS);
        }

        Ok(events)
    }

    fn handle_pass(&mut self, seat: Seat) -> Result<Vec<GameEvent>, GameError> {
        if self.last_play.is_none() {
            return Err(GameError::IllegalMove("cannot pass when leading a trick".into()));
        }

        self.table_plays[seat] = Some(TablePlay {
            passed: true,
            cards: Vec::new(),
            pattern: None,
        });
        self.consecutive_passes += 1;

        let trick_cleared = self.consecutive_passes >= NUM_SEATS - 1;
        if trick_cleared {
            self.last_play = None;
            self.consecutive_passes = 0;
        }
        self.current_turn = Some((seat + 1) % NUM_SEATS);

        Ok(vec![GameEvent {
            kind: "pass".into(),
            payload: json!({
                "seat": seat,
                "trick_cleared": trick_cleared,
            }),
        }])
    }

    fn finish_game(&mut self, winner: Seat, events: &mut Vec<GameEvent>) {
        let landlord = self.landlord.unwrap_or(0);
        let d1 = (landlord + 1) % NUM_SEATS;
        let d2 = (landlord + 2) % NUM_SEATS;

        let defenders_win = winner != landlord;
        if defenders_win {
            self.spring = false;
            self.anti_spring = self.plays_count[landlord] == 1;
        } else {
            self.spring = self.plays_count[d1] == 0 && self.plays_count[d2] == 0;
            self.anti_spring = false;
        }

        let base_exp = self.rocket_count
            + self.bomb_count
            + u32::from(self.spring)
            + u32::from(self.anti_spring);
        let landlord_redoubled = self.doubled[landlord].unwrap_or(false);
        let sign = if defenders_win { 1_i32 } else { -1_i32 };
        let bid = i32::from(self.highest_bid);

        let mut scores = vec![0_i32; NUM_SEATS];
        for def in [d1, d2] {
            let def_doubled = self.doubled[def].unwrap_or(false);
            let exp = base_exp
                + u32::from(def_doubled)
                + u32::from(def_doubled && landlord_redoubled);
            let factor = 1_i32.checked_shl(exp).unwrap_or(i32::MAX / 4);
            scores[def] = bid.saturating_mul(sign).saturating_mul(factor);
        }
        scores[landlord] = -(scores[d1] + scores[d2]);

        let mut winners = if defenders_win {
            vec![d1, d2]
        } else {
            vec![landlord]
        };
        winners.sort_unstable();

        let reason = if self.spring {
            "landlord_win_spring"
        } else if self.anti_spring {
            "defenders_win_anti_spring"
        } else if defenders_win {
            "defenders_win"
        } else {
            "landlord_win"
        };

        let outcome = GameOutcome {
            winners,
            is_draw: false,
            voided: false,
            reason: reason.into(),
            scores: Some(scores),
        };

        self.stage = Stage::Finished;
        self.current_turn = None;
        self.outcome = Some(outcome.clone());

        events.push(GameEvent {
            kind: "game_over".into(),
            payload: json!({
                "outcome": outcome,
                "spring": self.spring,
                "anti_spring": self.anti_spring,
            }),
        });
    }

    fn base_multiplier(&self) -> i32 {
        let exp = self.rocket_count
            + self.bomb_count
            + u32::from(self.spring)
            + u32::from(self.anti_spring);
        1_i32.checked_shl(exp).unwrap_or(i32::MAX)
    }
    pub fn replay_view(&self) -> Doudizhu3View {
        Doudizhu3View {
            variant: "doudizhu3",
            stage: self.stage,
            current_turn: self.current_turn,
            my_seat: None,
            my_hand: None,
            hand_counts: self.hands.iter().map(Vec::len).collect(),
            landlord: self.landlord,
            highest_bid: self.highest_bid,
            bids: self.bids.to_vec(),
            doubled: self.doubled.to_vec(),
            kitty: Some(self.kitty.to_vec()),
            last_play: self.last_play.as_ref().map(|p| p.record.clone()),
            table_plays: self.table_plays.to_vec(),
            can_pass: false,
            multiplier: self.base_multiplier(),
            bomb_count: self.bomb_count + self.rocket_count,
            revealed_hands: Some(self.hands.to_vec()),
            phase: self.phase(),
            outcome: self.outcome.clone(),
        }
    }
}

impl Game for Doudizhu3Game {
    type Action = Doudizhu3Action;
    type View = Doudizhu3View;

    fn apply(&mut self, seat: Seat, action: Self::Action) -> Result<Vec<GameEvent>, GameError> {
        if self.stage == Stage::Finished {
            return Err(GameError::AlreadyFinished);
        }
        if seat >= NUM_SEATS {
            return Err(GameError::InvalidSeat(seat));
        }
        if self.current_turn != Some(seat) {
            return Err(GameError::NotYourTurn);
        }

        match (self.stage, action) {
            (Stage::Bidding, Doudizhu3Action::Bid { score }) => self.handle_bid(seat, score),
            (Stage::Doubling | Stage::Redoubling, Doudizhu3Action::Double { double }) => {
                self.handle_double(seat, double)
            }
            (Stage::Playing, Doudizhu3Action::Play { card_ids }) => {
                self.handle_play(seat, &card_ids)
            }
            (Stage::Playing, Doudizhu3Action::Pass) => self.handle_pass(seat),
            (stage, _) => Err(GameError::InvalidPhase(format!(
                "action not allowed during {stage:?}"
            ))),
        }
    }

    fn on_timeout(&mut self, seat: Seat) -> Result<Vec<GameEvent>, GameError> {
        if self.stage == Stage::Finished {
            return Err(GameError::AlreadyFinished);
        }
        if seat >= NUM_SEATS {
            return Err(GameError::InvalidSeat(seat));
        }
        if self.current_turn != Some(seat) {
            return Err(GameError::NotYourTurn);
        }

        match self.stage {
            Stage::Bidding => self.apply(seat, Doudizhu3Action::Bid { score: 0 }),
            Stage::Doubling | Stage::Redoubling => {
                self.apply(seat, Doudizhu3Action::Double { double: false })
            }
            Stage::Playing => {
                if self.last_play.is_none() {
                    let smallest = self.hands[seat]
                        .last()
                        .ok_or_else(|| GameError::IllegalMove("hand is empty".into()))?;
                    self.apply(
                        seat,
                        Doudizhu3Action::Play {
                            card_ids: vec![smallest.id],
                        },
                    )
                } else {
                    self.apply(seat, Doudizhu3Action::Pass)
                }
            }
            Stage::Finished => Err(GameError::AlreadyFinished),
        }
    }

    fn on_disconnect_timeout(&mut self, seat: Seat) -> Result<Vec<GameEvent>, GameError> {
        if self.stage == Stage::Finished {
            return Err(GameError::AlreadyFinished);
        }
        if seat >= NUM_SEATS {
            return Err(GameError::InvalidSeat(seat));
        }

        let outcome = GameOutcome {
            winners: Vec::new(),
            is_draw: false,
            voided: true,
            reason: format!("seat_{seat}_disconnected"),
            scores: None,
        };
        self.stage = Stage::Finished;
        self.current_turn = None;
        self.outcome = Some(outcome.clone());

        Ok(vec![GameEvent {
            kind: "match_voided".into(),
            payload: json!({
                "disconnected_seat": seat,
                "outcome": outcome,
            }),
        }])
    }

    fn view(&self, viewer: Viewer) -> Self::View {
        let (my_seat, my_hand) = match viewer {
            Viewer::Player { seat } if seat < NUM_SEATS => {
                (Some(seat), Some(self.hands[seat].clone()))
            }
            _ => (None, None),
        };

        let kitty = if self.kitty_revealed {
            Some(self.kitty.clone())
        } else {
            None
        };

        let revealed_hands = if self.stage == Stage::Finished {
            Some(self.hands.to_vec())
        } else {
            None
        };

        Doudizhu3View {
            variant: "doudizhu3",
            stage: self.stage,
            current_turn: self.current_turn,
            my_seat,
            my_hand,
            hand_counts: self.hands.iter().map(Vec::len).collect(),
            landlord: self.landlord,
            highest_bid: self.highest_bid,
            bids: self.bids.to_vec(),
            doubled: self.doubled.to_vec(),
            kitty,
            last_play: self.last_play.as_ref().map(|p| p.record.clone()),
            table_plays: self.table_plays.to_vec(),
            can_pass: my_seat.is_some()
                && my_seat == self.current_turn
                && self.stage == Stage::Playing
                && self.last_play.is_some(),
            multiplier: self.base_multiplier(),
            bomb_count: self.bomb_count + self.rocket_count,
            revealed_hands,
            phase: self.phase(),
            outcome: self.outcome.clone(),
        }
    }

    fn phase(&self) -> Phase {
        match self.stage {
            Stage::Bidding | Stage::Doubling | Stage::Redoubling => Phase::Setup,
            Stage::Playing => Phase::Playing,
            Stage::Finished => Phase::Finished,
        }
    }

    fn current_turn(&self) -> Option<Seat> {
        self.current_turn
    }

    fn outcome(&self) -> Option<GameOutcome> {
        self.outcome.clone()
    }
}

/// Builds a standard 54-card deck with IDs `0..54`.
pub fn standard_deck_54() -> Vec<Card> {
    let suits = [Suit::Spade, Suit::Heart, Suit::Club, Suit::Diamond];
    let mut deck = Vec::with_capacity(54);
    let mut id = 0_u8;
    for rank in RANK_MIN..=RANK_TWO {
        for suit in suits {
            deck.push(Card { id, rank, suit });
            id += 1;
        }
    }
    deck.push(Card {
        id: 52,
        rank: RANK_SMALL_JOKER,
        suit: Suit::JokerSmall,
    });
    deck.push(Card {
        id: 53,
        rank: RANK_BIG_JOKER,
        suit: Suit::JokerBig,
    });
    deck
}

fn deal_shuffled<R: Rng + ?Sized>(rng: &mut R) -> ([Vec<Card>; NUM_SEATS], Vec<Card>) {
    let mut deck = standard_deck_54();
    deck.shuffle(rng);
    let h0 = deck[0..CARDS_PER_HAND].to_vec();
    let h1 = deck[CARDS_PER_HAND..CARDS_PER_HAND * 2].to_vec();
    let h2 = deck[CARDS_PER_HAND * 2..CARDS_PER_HAND * 3].to_vec();
    let kitty = deck[CARDS_PER_HAND * 3..CARDS_PER_HAND * 3 + KITTY_SIZE].to_vec();
    ([h0, h1, h2], kitty)
}

fn sort_cards(cards: &mut [Card]) {
    cards.sort_by(|a, b| {
        b.rank
            .cmp(&a.rank)
            .then_with(|| a.suit.cmp(&b.suit))
            .then_with(|| a.id.cmp(&b.id))
    });
}

/// Classifies a slice of cards according to the 2016 National Sports Administration 3-player rules.
pub fn classify_pattern3(cards: &[Card]) -> Result<Pattern3, GameError> {
    let len = cards.len();
    if len == 0 {
        return Err(GameError::IllegalMove("cannot classify empty hand".into()));
    }

    let mut counts = [0_u8; 18];
    for card in cards {
        if card.rank < RANK_MIN || card.rank > RANK_BIG_JOKER {
            return Err(GameError::IllegalMove(format!(
                "invalid card rank {}",
                card.rank
            )));
        }
        counts[usize::from(card.rank)] += 1;
    }

    // 1. Single
    if len == 1 {
        return Ok(Pattern3::Single {
            rank: cards[0].rank,
        });
    }

    // 2. Rocket or Pair
    if len == 2 {
        if counts[usize::from(RANK_SMALL_JOKER)] == 1 && counts[usize::from(RANK_BIG_JOKER)] == 1 {
            return Ok(Pattern3::Rocket);
        }
        if let Some(rank) = find_single_rank_with_count(&counts, 2) {
            return Ok(Pattern3::Pair { rank });
        }
        return Err(GameError::IllegalMove("invalid 2-card combination".into()));
    }

    // 3. Triple
    if len == 3 {
        if let Some(rank) = find_single_rank_with_count(&counts, 3) {
            return Ok(Pattern3::Triple { rank });
        }
        return Err(GameError::IllegalMove("invalid 3-card combination".into()));
    }

    // 4. Bomb or Triple+Single
    if len == 4 {
        if let Some(rank) = find_single_rank_with_count(&counts, 4) {
            return Ok(Pattern3::Bomb { rank });
        }
        if let Some(rank) = find_unique_rank_with_count(&counts, 3) {
            return Ok(Pattern3::TripleSingle { rank });
        }
        return Err(GameError::IllegalMove("invalid 4-card combination".into()));
    }

    // 5. Triple+Pair (check before straight; disjoint anyway)
    if len == 5
        && let Some(triple_rank) = find_unique_rank_with_count(&counts, 3)
        && find_unique_rank_with_count(&counts, 2).is_some()
    {
        return Ok(Pattern3::TriplePair { rank: triple_rank });
    }

    // 6. Straight (>=5 consecutive singles in 3..=A)
    if len >= 5
        && let Some(high_rank) = detect_consecutive_exact(&counts, len, 1)
    {
        return Ok(Pattern3::Straight {
            high_rank,
            len: len as u8,
        });
    }

    // 7. Consecutive Pairs (>=3 consecutive pairs in 3..=A)
    if len >= 6
        && len.is_multiple_of(2)
        && let Some(high_rank) = detect_consecutive_exact(&counts, len / 2, 2)
    {
        return Ok(Pattern3::ConsecutivePairs {
            high_rank,
            pairs: (len / 2) as u8,
        });
    }

    // 8. Pure Airplane (>=2 consecutive triples in 3..=A)
    if len >= 6
        && len.is_multiple_of(3)
        && let Some(high_rank) = detect_consecutive_exact(&counts, len / 3, 3)
    {
        return Ok(Pattern3::Airplane {
            high_rank,
            triples: (len / 3) as u8,
        });
    }

    // 9. Four + 2 Singles (kicker cannot be Rocket; 2 same-rank cards permitted)
    if len == 6
        && let Some(quad_rank) = find_unique_rank_with_count(&counts, 4)
    {
        let has_rocket_kicker =
            counts[usize::from(RANK_SMALL_JOKER)] == 1 && counts[usize::from(RANK_BIG_JOKER)] == 1;
        if has_rocket_kicker {
            return Err(GameError::IllegalMove(
                "four-with-two kicker cannot be a rocket".into(),
            ));
        }
        return Ok(Pattern3::FourTwoSingles { rank: quad_rank });
    }

    // 10. Four + 2 Pairs (two distinct pairs; kicker cannot be a Bomb)
    if len == 8
        && let Some(quad_rank) = find_unique_rank_with_count(&counts, 4)
    {
        let mut pair_ranks = 0_usize;
        let mut valid_kickers = true;
        for (rank, &count) in counts.iter().enumerate().skip(usize::from(RANK_MIN)) {
            if rank == usize::from(quad_rank) {
                continue;
            }
            match count {
                0 => {}
                2 => pair_ranks += 1,
                _ => {
                    valid_kickers = false;
                    break;
                }
            }
        }
        if valid_kickers && pair_ranks == 2 {
            return Ok(Pattern3::FourTwoPairs { rank: quad_rank });
        }
    }

    // 11. Airplane + Pairs (len = 5 * k, k >= 2)
    if len >= 10 && len.is_multiple_of(5) {
        let k = len / 5;
        if let Some(high_rank) = detect_airplane_pairs(&counts, k) {
            return Ok(Pattern3::AirplanePairs {
                high_rank,
                triples: k as u8,
            });
        }
    }

    // 12. Airplane + Singles (len = 4 * k, k >= 2)
    if len >= 8 && len.is_multiple_of(4) {
        let k = len / 4;
        if let Some(high_rank) = detect_airplane_singles(&counts, k) {
            return Ok(Pattern3::AirplaneSingles {
                high_rank,
                triples: k as u8,
            });
        }
    }

    Err(GameError::IllegalMove("unrecognized card pattern".into()))
}

fn find_single_rank_with_count(counts: &[u8; 18], target: u8) -> Option<u8> {
    let mut found = None;
    for (rank, &c) in counts.iter().enumerate().skip(usize::from(RANK_MIN)) {
        if c == target {
            if found.is_some() {
                return None;
            }
            found = Some(rank as u8);
        } else if c != 0 {
            return None;
        }
    }
    found
}

fn find_unique_rank_with_count(counts: &[u8; 18], target: u8) -> Option<u8> {
    let mut found = None;
    for (rank, &c) in counts.iter().enumerate().skip(usize::from(RANK_MIN)) {
        if c == target {
            if found.is_some() {
                return None;
            }
            found = Some(rank as u8);
        }
    }
    found
}

fn detect_consecutive_exact(counts: &[u8; 18], expected_groups: usize, group_size: u8) -> Option<u8> {
    if counts[usize::from(RANK_TWO)] != 0
        || counts[usize::from(RANK_SMALL_JOKER)] != 0
        || counts[usize::from(RANK_BIG_JOKER)] != 0
    {
        return None;
    }

    let mut min_rank = None;
    let mut max_rank = None;
    let mut group_count = 0_usize;

    for rank in RANK_MIN..=RANK_ACE {
        let c = counts[usize::from(rank)];
        if c == group_size {
            if min_rank.is_none() {
                min_rank = Some(rank);
            }
            max_rank = Some(rank);
            group_count += 1;
        } else if c != 0 {
            return None;
        }
    }

    let (min_r, max_r) = (min_rank?, max_rank?);
    if group_count == expected_groups && usize::from(max_r - min_r + 1) == expected_groups {
        Some(max_r)
    } else {
        None
    }
}

fn detect_airplane_singles(counts: &[u8; 18], k: usize) -> Option<u8> {
    if k < 2 || k > usize::from(RANK_ACE - RANK_MIN + 1) {
        return None;
    }

    for start in RANK_MIN..=(RANK_ACE + 1 - k as u8) {
        let end = start + k as u8 - 1;
        if !(start..=end).all(|r| counts[usize::from(r)] >= 3) {
            continue;
        }

        let mut rem = *counts;
        for r in start..=end {
            rem[usize::from(r)] -= 3;
        }

        // Body ranks must not also be used as single kickers (forbids splitting Bombs like 5555+6666).
        if !(start..=end).all(|r| rem[usize::from(r)] == 0) {
            continue;
        }

        // Kicker cannot be Rocket.
        if rem[usize::from(RANK_SMALL_JOKER)] >= 1 && rem[usize::from(RANK_BIG_JOKER)] >= 1 {
            continue;
        }

        // Kicker cannot contain a Bomb (4 of a kind).
        if rem.iter().skip(usize::from(RANK_MIN)).any(|&c| c >= 4) {
            continue;
        }

        // Kicker cannot contain a triple extending the airplane's consecutive chain.
        if start > RANK_MIN && rem[usize::from(start - 1)] >= 3 {
            continue;
        }
        if end < RANK_ACE && rem[usize::from(end + 1)] >= 3 {
            continue;
        }

        return Some(end);
    }

    None
}

fn detect_airplane_pairs(counts: &[u8; 18], k: usize) -> Option<u8> {
    if k < 2 || k > usize::from(RANK_ACE - RANK_MIN + 1) {
        return None;
    }

    for start in RANK_MIN..=(RANK_ACE + 1 - k as u8) {
        let end = start + k as u8 - 1;
        if !(start..=end).all(|r| counts[usize::from(r)] >= 3) {
            continue;
        }

        let mut rem = *counts;
        for r in start..=end {
            rem[usize::from(r)] -= 3;
        }

        // Body ranks must not contain leftover cards, then every remaining rank must be 0 or 2
        // (forbids Rocket, Bomb, odd kickers, and extending triples).
        let mut pair_count = 0_usize;
        let mut valid = true;
        for &c in rem.iter().skip(usize::from(RANK_MIN)) {
            match c {
                0 => {}
                2 => pair_count += 1,
                _ => {
                    valid = false;
                    break;
                }
            }
        }

        if valid && pair_count == k {
            return Some(end);
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;
    use std::collections::HashSet;

    fn card(rank: u8, suit_idx: u8) -> Card {
        match rank {
            RANK_SMALL_JOKER => Card {
                id: 52,
                rank: RANK_SMALL_JOKER,
                suit: Suit::JokerSmall,
            },
            RANK_BIG_JOKER => Card {
                id: 53,
                rank: RANK_BIG_JOKER,
                suit: Suit::JokerBig,
            },
            r => {
                let suits = [Suit::Spade, Suit::Heart, Suit::Club, Suit::Diamond];
                let id = (r - RANK_MIN) * 4 + suit_idx;
                Card {
                    id,
                    rank: r,
                    suit: suits[usize::from(suit_idx)],
                }
            }
        }
    }

    fn cards_from_ranks(ranks: &[u8]) -> Vec<Card> {
        let mut seen = [0_u8; 18];
        ranks
            .iter()
            .map(|&r| {
                let s = seen[usize::from(r)];
                seen[usize::from(r)] += 1;
                card(r, s)
            })
            .collect()
    }

    fn collect_card_ids_in_json(val: &Value, out: &mut HashSet<u8>) {
        match val {
            Value::Object(map) => {
                if let (Some(id), Some(_rank), Some(_suit)) =
                    (map.get("id").and_then(Value::as_u64), map.get("rank"), map.get("suit"))
                {
                    out.insert(id as u8);
                }
                for v in map.values() {
                    collect_card_ids_in_json(v, out);
                }
            }
            Value::Array(arr) => {
                for v in arr {
                    collect_card_ids_in_json(v, out);
                }
            }
            _ => {}
        }
    }

    #[test]
    fn deck_has_54_unique_cards_and_deal_sizes_match_standard() {
        let deck = standard_deck_54();
        assert_eq!(deck.len(), 54);
        let ids: HashSet<u8> = deck.iter().map(|c| c.id).collect();
        assert_eq!(ids.len(), 54);

        let game = Doudizhu3Game::new();
        assert_eq!(game.hands[0].len(), 17);
        assert_eq!(game.hands[1].len(), 17);
        assert_eq!(game.hands[2].len(), 17);
        assert_eq!(game.kitty.len(), 3);
        assert_eq!(game.phase(), Phase::Setup);
    }

    #[test]
    fn classify_all_official_patterns() {
        assert_eq!(
            classify_pattern3(&cards_from_ranks(&[16, 17])).unwrap(),
            Pattern3::Rocket
        );
        assert_eq!(
            classify_pattern3(&cards_from_ranks(&[8, 8, 8, 8])).unwrap(),
            Pattern3::Bomb { rank: 8 }
        );
        assert_eq!(
            classify_pattern3(&cards_from_ranks(&[15])).unwrap(),
            Pattern3::Single { rank: 15 }
        );
        assert_eq!(
            classify_pattern3(&cards_from_ranks(&[14, 14])).unwrap(),
            Pattern3::Pair { rank: 14 }
        );
        assert_eq!(
            classify_pattern3(&cards_from_ranks(&[9, 9, 9])).unwrap(),
            Pattern3::Triple { rank: 9 }
        );
        assert_eq!(
            classify_pattern3(&cards_from_ranks(&[9, 9, 9, 17])).unwrap(),
            Pattern3::TripleSingle { rank: 9 }
        );
        assert_eq!(
            classify_pattern3(&cards_from_ranks(&[9, 9, 9, 15, 15])).unwrap(),
            Pattern3::TriplePair { rank: 9 }
        );
        assert_eq!(
            classify_pattern3(&cards_from_ranks(&[10, 11, 12, 13, 14])).unwrap(),
            Pattern3::Straight {
                high_rank: 14,
                len: 5
            }
        );
        assert_eq!(
            classify_pattern3(&cards_from_ranks(&[3, 3, 4, 4, 5, 5])).unwrap(),
            Pattern3::ConsecutivePairs {
                high_rank: 5,
                pairs: 3
            }
        );
        assert_eq!(
            classify_pattern3(&cards_from_ranks(&[6, 6, 6, 7, 7, 7])).unwrap(),
            Pattern3::Airplane {
                high_rank: 7,
                triples: 2
            }
        );
        assert_eq!(
            classify_pattern3(&cards_from_ranks(&[3, 3, 3, 4, 4, 4, 9, 15])).unwrap(),
            Pattern3::AirplaneSingles {
                high_rank: 4,
                triples: 2
            }
        );
        // Non-adjacent triple as 3 single kickers is allowed by 2016 literal rule.
        assert_eq!(
            classify_pattern3(&cards_from_ranks(&[3, 3, 3, 4, 4, 4, 5, 5, 5, 7, 7, 7])).unwrap(),
            Pattern3::AirplaneSingles {
                high_rank: 5,
                triples: 3
            }
        );
        assert_eq!(
            classify_pattern3(&cards_from_ranks(&[3, 3, 3, 4, 4, 4, 15, 15, 9, 9])).unwrap(),
            Pattern3::AirplanePairs {
                high_rank: 4,
                triples: 2
            }
        );
        assert_eq!(
            classify_pattern3(&cards_from_ranks(&[5, 5, 5, 5, 6, 7])).unwrap(),
            Pattern3::FourTwoSingles { rank: 5 }
        );
        assert_eq!(
            classify_pattern3(&cards_from_ranks(&[5, 5, 5, 5, 6, 6])).unwrap(),
            Pattern3::FourTwoSingles { rank: 5 }
        );
        assert_eq!(
            classify_pattern3(&cards_from_ranks(&[5, 5, 5, 5, 6, 6, 15, 15])).unwrap(),
            Pattern3::FourTwoPairs { rank: 5 }
        );
    }

    #[test]
    fn rejects_invalid_patterns_and_ambiguities() {
        // 2 or Joker in straight / consecutive pairs / airplane body
        assert!(classify_pattern3(&cards_from_ranks(&[11, 12, 13, 14, 15])).is_err());
        assert!(classify_pattern3(&cards_from_ranks(&[13, 13, 14, 14, 15, 15])).is_err());
        assert!(classify_pattern3(&cards_from_ranks(&[14, 14, 14, 15, 15, 15])).is_err());

        // Kicker cannot be Rocket
        assert!(classify_pattern3(&cards_from_ranks(&[5, 5, 5, 5, 16, 17])).is_err());
        assert!(classify_pattern3(&cards_from_ranks(&[3, 3, 3, 4, 4, 4, 16, 17])).is_err());

        // Kicker cannot be Bomb or reuse triples from a 4-of-a-kind bomb in the airplane body
        assert!(classify_pattern3(&cards_from_ranks(&[5, 5, 5, 5, 8, 8, 8, 8])).is_err());
        assert!(classify_pattern3(&cards_from_ranks(&[5, 5, 5, 5, 6, 6, 6, 6])).is_err());
        assert!(classify_pattern3(&cards_from_ranks(&[5, 5, 5, 5, 6, 6, 6, 8])).is_err());
        assert!(
            classify_pattern3(&cards_from_ranks(&[3, 3, 3, 4, 4, 4, 5, 5, 5, 5])).is_err()
        );
        assert!(
            classify_pattern3(&cards_from_ranks(&[3, 3, 3, 4, 4, 4, 5, 5, 5, 6, 6, 6, 9, 9, 9, 9]))
                .is_err()
        );

        // Kicker cannot extend airplane's consecutive triple chain:
        // 333 444 555 666 777 888 + 9, J (20 cards) must be rejected.
        assert!(
            classify_pattern3(&cards_from_ranks(&[
                3, 3, 3, 4, 4, 4, 5, 5, 5, 6, 6, 6, 7, 7, 7, 8, 8, 8, 9, 11
            ]))
            .is_err()
        );

        // 333 444 555 666 is pure Airplane(4), NOT AirplaneSingles(3).
        assert_eq!(
            classify_pattern3(&cards_from_ranks(&[3, 3, 3, 4, 4, 4, 5, 5, 5, 6, 6, 6])).unwrap(),
            Pattern3::Airplane {
                high_rank: 6,
                triples: 4
            }
        );

        // Triple+Single cannot beat Triple+Pair and vice versa
        let ts = Pattern3::TripleSingle { rank: 10 };
        let tp = Pattern3::TriplePair { rank: 4 };
        assert!(!ts.beats(tp));
        assert!(!tp.beats(ts));

        // 20-card AirplaneSingles(5) vs AirplanePairs(4) are distinct subtypes and cannot beat each other
        let air_s20 = classify_pattern3(&cards_from_ranks(&[
            4, 4, 4, 5, 5, 5, 6, 6, 6, 7, 7, 7, 8, 8, 8, 9, 10, 11, 12, 13,
        ]))
        .unwrap();
        let air_p20 = classify_pattern3(&cards_from_ranks(&[
            3, 3, 3, 4, 4, 4, 5, 5, 5, 6, 6, 6, 9, 9, 10, 10, 11, 11, 12, 12,
        ]))
        .unwrap();
        assert!(matches!(air_s20, Pattern3::AirplaneSingles { triples: 5, .. }));
        assert!(matches!(air_p20, Pattern3::AirplanePairs { triples: 4, .. }));
        assert!(!air_s20.beats(air_p20));
        assert!(!air_p20.beats(air_s20));
    }

    #[test]
    fn pattern_hierarchy_rocket_over_bomb_over_normal() {
        let rocket = Pattern3::Rocket;
        let bomb_a = Pattern3::Bomb { rank: 14 };
        let bomb_3 = Pattern3::Bomb { rank: 3 };
        let single_big = Pattern3::Single { rank: 17 };
        let straight = Pattern3::Straight {
            high_rank: 14,
            len: 5,
        };

        assert!(rocket.beats(bomb_a));
        assert!(!bomb_a.beats(rocket));
        assert!(bomb_a.beats(bomb_3));
        assert!(!bomb_3.beats(bomb_a));
        assert!(bomb_3.beats(single_big));
        assert!(bomb_3.beats(straight));
        assert!(!straight.beats(bomb_3));
    }

    #[test]
    fn bidding_bid3_immediately_assigns_landlord_and_doubling_flow() {
        let deck = standard_deck_54();
        let mut game = Doudizhu3Game::from_deal(
            [
                deck[0..17].to_vec(),
                deck[17..34].to_vec(),
                deck[34..51].to_vec(),
            ],
            deck[51..54].to_vec(),
            1,
        );

        assert_eq!(game.current_turn(), Some(1));
        assert!(game.apply(0, Doudizhu3Action::Bid { score: 1 }).is_err());

        // Seat 1 bids 3 -> immediately becomes landlord, moves to Doubling starting at seat 2
        game.apply(1, Doudizhu3Action::Bid { score: 3 }).unwrap();
        assert_eq!(game.stage, Stage::Doubling);
        assert_eq!(game.landlord, Some(1));
        assert_eq!(game.current_turn(), Some(2));
        // Kitty still hidden before doubling completes!
        assert!(game.view(Viewer::Player { seat: 1 }).kitty.is_none());
        assert_eq!(game.hands[1].len(), 17);

        // Seat 2 doubles, Seat 0 does not -> Landlord (seat 1) enters Redoubling
        game.apply(2, Doudizhu3Action::Double { double: true }).unwrap();
        assert_eq!(game.current_turn(), Some(0));
        game.apply(0, Doudizhu3Action::Double { double: false }).unwrap();
        assert_eq!(game.stage, Stage::Redoubling);
        assert_eq!(game.current_turn(), Some(1));
        assert!(game.view(Viewer::Player { seat: 1 }).kitty.is_none());

        // Landlord redoubles -> kitty revealed & added to landlord hand, Playing starts
        game.apply(1, Doudizhu3Action::Double { double: true }).unwrap();
        assert_eq!(game.stage, Stage::Playing);
        assert_eq!(game.phase(), Phase::Playing);
        assert_eq!(game.current_turn(), Some(1));
        assert_eq!(game.hands[1].len(), 20);
        assert_eq!(game.view(Viewer::Spectator).kitty.unwrap().len(), 3);
    }

    #[test]
    fn bidding_all_pass_redeals_up_to_3_rounds_then_assigns_seat0() {
        let mut game = Doudizhu3Game::new();
        for round in 0..3 {
            for _ in 0..3 {
                let turn = game.current_turn().unwrap();
                game.apply(turn, Doudizhu3Action::Bid { score: 0 }).unwrap();
            }
            if round < 2 {
                assert_eq!(game.stage, Stage::Bidding);
                assert_eq!(game.landlord, None);
            }
        }
        assert_eq!(game.stage, Stage::Doubling);
        assert_eq!(game.landlord, Some(0));
        assert_eq!(game.highest_bid, 1);
        assert_eq!(game.current_turn(), Some(1));
    }

    #[test]
    fn scoring_spring_and_asymmetric_doubling_zero_sum() {
        // Construct a tiny hand setup where seat 0 (landlord) wins in 2 plays with a rocket + single,
        // defenders play 0 cards (Spring!), seat 1 doubled, seat 2 did not, seat 0 redoubled.
        let mut game = Doudizhu3Game::from_deal(
            [
                vec![card(16, 0), card(17, 0)], // seat 0: rocket
                vec![card(3, 0), card(4, 0)],   // seat 1
                vec![card(5, 0), card(6, 0)],   // seat 2
            ],
            vec![card(7, 0), card(7, 1), card(7, 2)], // kitty: triple 7
            0,
        );

        // Seat 0 bids 2, Seat 1 & 2 pass
        game.apply(0, Doudizhu3Action::Bid { score: 2 }).unwrap();
        game.apply(1, Doudizhu3Action::Bid { score: 0 }).unwrap();
        game.apply(2, Doudizhu3Action::Bid { score: 0 }).unwrap();
        // Seat 1 doubles, Seat 2 doesn't, Seat 0 redoubles
        game.apply(1, Doudizhu3Action::Double { double: true }).unwrap();
        game.apply(2, Doudizhu3Action::Double { double: false }).unwrap();
        game.apply(0, Doudizhu3Action::Double { double: true }).unwrap();

        // Seat 0 plays Rocket, seat 1 & 2 pass
        game.apply(0, Doudizhu3Action::Play { card_ids: vec![52, 53] }).unwrap();
        game.apply(1, Doudizhu3Action::Pass).unwrap();
        game.apply(2, Doudizhu3Action::Pass).unwrap();
        // Seat 0 plays triple 7 to empty hand (Spring!)
        let triple7_ids: Vec<u8> = game.hands[0].iter().map(|c| c.id).collect();
        game.apply(0, Doudizhu3Action::Play { card_ids: triple7_ids }).unwrap();

        assert_eq!(game.phase(), Phase::Finished);
        let outcome = game.outcome().unwrap();
        assert_eq!(outcome.winners, vec![0]);
        assert!(!outcome.voided);
        assert_eq!(outcome.reason, "landlord_win_spring");
        let scores = outcome.scores.unwrap();
        // bid = 2, rocket = 1, spring = 1 -> base_exp = 2
        // seat 1: doubled + redoubled -> exp = 4 -> 2 * (-1) * 16 = -32
        // seat 2: not doubled (redouble does not apply!) -> exp = 2 -> 2 * (-1) * 4 = -8
        // seat 0: -(-32 + -8) = +40
        assert_eq!(scores, vec![40, -32, -8]);
        assert_eq!(scores.iter().sum::<i32>(), 0);
    }

    #[test]
    fn scoring_anti_spring_zero_sum() {
        let mut game = Doudizhu3Game::from_deal(
            [
                vec![card(3, 0), card(15, 0)], // seat 0 (landlord)
                vec![card(4, 0)],              // seat 1 (defender) beats 3 and immediately empties!
                vec![card(5, 0), card(6, 0)],  // seat 2
            ],
            vec![card(8, 0), card(9, 0), card(10, 0)],
            0,
        );

        game.apply(0, Doudizhu3Action::Bid { score: 3 }).unwrap();
        game.apply(1, Doudizhu3Action::Double { double: false }).unwrap();
        game.apply(2, Doudizhu3Action::Double { double: false }).unwrap();

        // Landlord plays single 3
        game.apply(0, Doudizhu3Action::Play { card_ids: vec![card(3, 0).id] }).unwrap();
        // Seat 1 plays single 4 -> empties hand! Landlord played only 1 hand -> Anti-Spring!
        game.apply(1, Doudizhu3Action::Play { card_ids: vec![card(4, 0).id] }).unwrap();

        let outcome = game.outcome().unwrap();
        assert_eq!(outcome.winners, vec![1, 2]);
        assert_eq!(outcome.reason, "defenders_win_anti_spring");
        let scores = outcome.scores.unwrap();
        // bid = 3, anti_spring = 1 -> each defender +3 * 2 = +6, landlord -12
        assert_eq!(scores, vec![-12, 6, 6]);
        assert_eq!(scores.iter().sum::<i32>(), 0);
    }

    #[test]
    fn timeout_and_disconnect_timeout_behavior() {
        let mut game = Doudizhu3Game::from_deal(
            [
                vec![card(3, 0), card(14, 0)],
                vec![card(4, 0), card(15, 0)],
                vec![card(5, 0), card(13, 0)],
            ],
            vec![card(7, 0), card(8, 0), card(9, 0)],
            0,
        );

        // Bidding timeout -> bid 0
        game.on_timeout(0).unwrap();
        assert_eq!(game.bids[0], Some(0));
        // Seat 1 bids 3
        game.apply(1, Doudizhu3Action::Bid { score: 3 }).unwrap();
        // Doubling timeouts -> false, false -> transitions directly to Playing
        game.on_timeout(2).unwrap();
        game.on_timeout(0).unwrap();
        assert_eq!(game.stage, Stage::Playing);
        assert_eq!(game.current_turn(), Some(1));

        // Leading timeout -> plays smallest single card (rank 4)
        game.on_timeout(1).unwrap();
        assert_eq!(game.last_play.as_ref().unwrap().record.cards, vec![card(4, 0)]);

        // Following timeout -> passes
        game.on_timeout(2).unwrap();
        assert!(game.table_plays[2].as_ref().unwrap().passed);

        // Disconnect timeout -> voids match
        game.on_disconnect_timeout(0).unwrap();
        assert_eq!(game.phase(), Phase::Finished);
        let outcome = game.outcome().unwrap();
        assert!(outcome.voided);
        assert!(outcome.scores.is_none());
        assert!(outcome.winners.is_empty());
    }

    #[test]
    fn hidden_info_json_never_leaks_opponent_or_unrevealed_cards() {
        let game = Doudizhu3Game::new();

        let seat0_ids: HashSet<u8> = game.hands[0].iter().map(|c| c.id).collect();
        let seat1_ids: HashSet<u8> = game.hands[1].iter().map(|c| c.id).collect();
        let seat2_ids: HashSet<u8> = game.hands[2].iter().map(|c| c.id).collect();
        let kitty_ids: HashSet<u8> = game.kitty.iter().map(|c| c.id).collect();

        // Player 0 view during bidding: ONLY seat 0's cards may appear anywhere in JSON.
        let p0_json = serde_json::to_value(game.view(Viewer::Player { seat: 0 })).unwrap();
        assert!(p0_json["kitty"].is_null());
        assert!(p0_json["revealed_hands"].is_null());
        let mut p0_found = HashSet::new();
        collect_card_ids_in_json(&p0_json, &mut p0_found);
        assert_eq!(p0_found, seat0_ids);
        assert!(p0_found.is_disjoint(&seat1_ids));
        assert!(p0_found.is_disjoint(&seat2_ids));
        assert!(p0_found.is_disjoint(&kitty_ids));

        // Spectator view during bidding: ZERO cards may appear anywhere in JSON.
        let spec_json = serde_json::to_value(game.view(Viewer::Spectator)).unwrap();
        assert!(spec_json["my_hand"].is_null());
        assert!(spec_json["my_seat"].is_null());
        assert!(spec_json["kitty"].is_null());
        assert!(spec_json["revealed_hands"].is_null());
        let mut spec_found = HashSet::new();
        collect_card_ids_in_json(&spec_json, &mut spec_found);
        assert!(spec_found.is_empty());

        // Move into Playing so kitty is revealed, then re-verify opponent hands remain hidden.
        let mut playing = game;
        let first = playing.current_turn().unwrap();
        playing.apply(first, Doudizhu3Action::Bid { score: 3 }).unwrap();
        let d1 = playing.current_turn().unwrap();
        playing.apply(d1, Doudizhu3Action::Double { double: false }).unwrap();
        let d2 = playing.current_turn().unwrap();
        playing.apply(d2, Doudizhu3Action::Double { double: false }).unwrap();
        assert_eq!(playing.phase(), Phase::Playing);

        let d1_json = serde_json::to_value(playing.view(Viewer::Player { seat: d1 })).unwrap();
        assert!(d1_json["revealed_hands"].is_null());
        let mut d1_found = HashSet::new();
        collect_card_ids_in_json(&d1_json, &mut d1_found);
        let d1_expected: HashSet<u8> = playing.hands[d1]
            .iter()
            .chain(playing.kitty.iter())
            .map(|c| c.id)
            .collect();
        assert_eq!(d1_found, d1_expected);
        let d2_hand_ids: HashSet<u8> = playing.hands[d2].iter().map(|c| c.id).collect();
        assert!(d1_found.is_disjoint(&d2_hand_ids));

        let spec_playing_json = serde_json::to_value(playing.view(Viewer::Spectator)).unwrap();
        assert!(spec_playing_json["my_hand"].is_null());
        let mut spec_playing_found = HashSet::new();
        collect_card_ids_in_json(&spec_playing_json, &mut spec_playing_found);
        assert_eq!(spec_playing_found, kitty_ids);
    }

    #[test]
    fn wire_action_deserialization_and_view_contract_keys() {
        let bid: Doudizhu3Action =
            serde_json::from_str(r#"{"action":"bid","score":2}"#).unwrap();
        assert!(matches!(bid, Doudizhu3Action::Bid { score: 2 }));

        let dbl: Doudizhu3Action =
            serde_json::from_str(r#"{"action":"double","double":true}"#).unwrap();
        assert!(matches!(dbl, Doudizhu3Action::Double { double: true }));

        let play: Doudizhu3Action =
            serde_json::from_str(r#"{"action":"play","card_ids":[0,1]}"#).unwrap();
        assert!(matches!(play, Doudizhu3Action::Play { card_ids } if card_ids == vec![0, 1]));

        let pass: Doudizhu3Action = serde_json::from_str(r#"{"action":"pass"}"#).unwrap();
        assert!(matches!(pass, Doudizhu3Action::Pass));

        let game = Doudizhu3Game::new();
        let v = serde_json::to_value(game.view(Viewer::Player { seat: 0 })).unwrap();
        let obj = v.as_object().unwrap();
        for key in [
            "variant",
            "stage",
            "current_turn",
            "my_seat",
            "my_hand",
            "hand_counts",
            "landlord",
            "highest_bid",
            "bids",
            "doubled",
            "kitty",
            "last_play",
            "table_plays",
            "can_pass",
            "multiplier",
            "bomb_count",
            "revealed_hands",
            "phase",
            "outcome",
        ] {
            assert!(obj.contains_key(key), "missing view contract key: {key}");
        }
        assert_eq!(obj["variant"], "doudizhu3");
    }

    #[test]
    fn bidding_highest_wins_and_trick_clears_after_two_passes() {
        let mut game = Doudizhu3Game::from_deal(
            [
                vec![card(3, 0), card(10, 0)],
                vec![card(4, 0), card(11, 0)],
                vec![card(5, 0), card(12, 0)],
            ],
            vec![card(7, 0), card(8, 0), card(9, 0)],
            0,
        );

        // Seat 0 bids 1, Seat 1 bids 2, Seat 2 passes -> Seat 1 wins landlord
        let evs0 = game.apply(0, Doudizhu3Action::Bid { score: 1 }).unwrap();
        let mut leaked = HashSet::new();
        collect_card_ids_in_json(&serde_json::to_value(&evs0).unwrap(), &mut leaked);
        assert!(leaked.is_empty());

        // Bid equal to highest must be rejected
        assert!(game.apply(1, Doudizhu3Action::Bid { score: 1 }).is_err());
        game.apply(1, Doudizhu3Action::Bid { score: 2 }).unwrap();
        game.apply(2, Doudizhu3Action::Bid { score: 0 }).unwrap();
        assert_eq!(game.landlord, Some(1));
        assert_eq!(game.stage, Stage::Doubling);

        // Seat 2 does not double, Seat 0 doubles, Landlord (seat 1) declines redouble
        game.apply(2, Doudizhu3Action::Double { double: false }).unwrap();
        game.apply(0, Doudizhu3Action::Double { double: true }).unwrap();
        assert_eq!(game.stage, Stage::Redoubling);
        game.apply(1, Doudizhu3Action::Double { double: false }).unwrap();
        assert_eq!(game.stage, Stage::Playing);

        // Cannot pass on free lead
        assert!(game.apply(1, Doudizhu3Action::Pass).is_err());

        // Seat 1 leads 4; Seat 2 passes; Seat 0 passes -> trick clears, Seat 1 leads again
        game.apply(1, Doudizhu3Action::Play { card_ids: vec![card(4, 0).id] }).unwrap();
        assert!(game.view(Viewer::Player { seat: 2 }).can_pass);
        game.apply(2, Doudizhu3Action::Pass).unwrap();
        assert!(game.view(Viewer::Player { seat: 0 }).can_pass);
        game.apply(0, Doudizhu3Action::Pass).unwrap();
        assert!(!game.view(Viewer::Player { seat: 1 }).can_pass);
        assert_eq!(game.current_turn(), Some(1));
    }
}
