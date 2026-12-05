use rand::Rng;
use rand::seq::SliceRandom;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::games::{Game, GameError, GameEvent, GameOutcome, Phase, Seat, Viewer};

pub use super::doudizhu3::{Card, PlayRecord, Suit, TablePlay};

const NUM_SEATS: usize = 4;
const CARDS_PER_HAND: usize = 25;
const KITTY_SIZE: usize = 8;
const DECK_SIZE: usize = 108;
const MAX_ALL_PASS_ROUNDS: u8 = 3;

const RANK_MIN: u8 = 3;
const RANK_ACE: u8 = 14;
const RANK_TWO: u8 = 15;
const RANK_SMALL_JOKER: u8 = 16;
const RANK_BIG_JOKER: u8 = 17;

/// Sub-stage within a 4-player Doudizhu hand.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    Bidding,
    Playing,
    Finished,
}

/// Closed legal pattern set under Tencent QQ 4-player Doudizhu (`rule90`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pattern4 {
    HeavenlyBomb,
    Bomb { count: u8, rank: u8 },
    Single { rank: u8 },
    Pair { rank: u8 },
    Triple { rank: u8 },
    TriplePair { rank: u8 },
    Straight { high_rank: u8, len: u8 },
    ConsecutivePairs { high_rank: u8, pairs: u8 },
    ConsecutiveTriples { high_rank: u8, triples: u8 },
    AirplanePairs { high_rank: u8, triples: u8 },
}

impl Pattern4 {
    /// Wire-format pattern identifier.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::HeavenlyBomb => "heavenly_bomb",
            Self::Bomb { .. } => "bomb",
            Self::Single { .. } => "single",
            Self::Pair { .. } => "pair",
            Self::Triple { .. } => "triple",
            Self::TriplePair { .. } => "triple_pair",
            Self::Straight { .. } => "straight",
            Self::ConsecutivePairs { .. } => "consecutive_pairs",
            Self::ConsecutiveTriples { .. } => "consecutive_triples",
            Self::AirplanePairs { .. } => "airplane_pairs",
        }
    }

    /// Primary rank used for comparison.
    pub fn main_rank(self) -> u8 {
        match self {
            Self::HeavenlyBomb => RANK_BIG_JOKER,
            Self::Bomb { rank, .. }
            | Self::Single { rank }
            | Self::Pair { rank }
            | Self::Triple { rank }
            | Self::TriplePair { rank } => rank,
            Self::Straight { high_rank, .. }
            | Self::ConsecutivePairs { high_rank, .. }
            | Self::ConsecutiveTriples { high_rank, .. }
            | Self::AirplanePairs { high_rank, .. } => high_rank,
        }
    }

    /// Returns `true` if `self` legally beats `prev` under `rule90`.
    pub fn beats(self, prev: Self) -> bool {
        match (self, prev) {
            (Self::HeavenlyBomb, _) => true,
            (_, Self::HeavenlyBomb) => false,
            (
                Self::Bomb {
                    count: ca,
                    rank: ra,
                },
                Self::Bomb {
                    count: cb,
                    rank: rb,
                },
            ) => ca > cb || (ca == cb && ra > rb),
            (Self::Bomb { .. }, _) => true,
            (_, Self::Bomb { .. }) => false,
            (Self::Single { rank: a }, Self::Single { rank: b }) => a > b,
            (Self::Pair { rank: a }, Self::Pair { rank: b }) => a > b,
            (Self::Triple { rank: a }, Self::Triple { rank: b }) => a > b,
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
                Self::ConsecutiveTriples {
                    high_rank: a,
                    triples: ta,
                },
                Self::ConsecutiveTriples {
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
            _ => false,
        }
    }
}

/// Actions accepted by the 4-player Doudizhu engine.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Doudizhu4Action {
    Bid { score: u8 },
    Double { double: bool },
    Play { card_ids: Vec<u8> },
    Pass,
}

/// Filtered per-viewer snapshot matching `docs/GAME_PROTOCOL_CONTRACT.md` section 3.
#[derive(Debug, Clone, Serialize)]
pub struct Doudizhu4View {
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
    pattern: Pattern4,
}

/// 4-player Doudizhu game state (Tencent QQ `rule90` + `rule210`, 2 decks / 108 cards).
#[derive(Debug, Clone)]
pub struct Doudizhu4Game {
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
    last_play: Option<ActivePlay>,
    table_plays: [Option<TablePlay>; NUM_SEATS],
    consecutive_passes: usize,
    plays_count: [u32; NUM_SEATS],
    bomb_count: u32,
    multiplier: i32,
    outcome: Option<GameOutcome>,
}

impl Default for Doudizhu4Game {
    fn default() -> Self {
        Self::new()
    }
}

impl Doudizhu4Game {
    /// Creates a new shuffled 4-player Doudizhu game with a random starting bidder.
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
            last_play: None,
            table_plays: [None, None, None, None],
            consecutive_passes: 0,
            plays_count: [0; NUM_SEATS],
            bomb_count: 0,
            multiplier: 1,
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
            self.assign_landlord_and_start(seat, 3, &mut events);
            return Ok(events);
        }

        if self.bid_turns_taken == NUM_SEATS {
            if let Some(ll) = self.highest_bidder {
                self.assign_landlord_and_start(ll, self.highest_bid, &mut events);
            } else {
                self.all_pass_rounds += 1;
                if self.all_pass_rounds >= MAX_ALL_PASS_ROUNDS {
                    let outcome = GameOutcome {
                        winners: Vec::new(),
                        is_draw: false,
                        voided: true,
                        reason: "three_all_pass_rounds".into(),
                        scores: None,
                    };
                    self.stage = Stage::Finished;
                    self.current_turn = None;
                    self.outcome = Some(outcome.clone());
                    events.push(GameEvent {
                        kind: "match_voided".into(),
                        payload: json!({
                            "reason": "three_all_pass_rounds",
                            "outcome": outcome,
                        }),
                    });
                } else {
                    self.redeal(&mut events);
                }
            }
        } else {
            self.current_turn = Some((seat + 1) % NUM_SEATS);
        }

        Ok(events)
    }

    fn assign_landlord_and_start(
        &mut self,
        landlord: Seat,
        bid_score: u8,
        events: &mut Vec<GameEvent>,
    ) {
        self.landlord = Some(landlord);
        self.highest_bid = bid_score;
        self.kitty_revealed = true;
        self.hands[landlord].extend_from_slice(&self.kitty);
        sort_cards(&mut self.hands[landlord]);
        self.stage = Stage::Playing;
        self.current_turn = Some(landlord);

        events.push(GameEvent {
            kind: "landlord_assigned".into(),
            payload: json!({
                "landlord": landlord,
                "bid_score": bid_score,
            }),
        });
        events.push(GameEvent {
            kind: "kitty_revealed".into(),
            payload: json!({
                "landlord": landlord,
                "kitty": self.kitty,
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

        events.push(GameEvent {
            kind: "redeal".into(),
            payload: json!({
                "round": self.all_pass_rounds + 1,
                "starting_seat": self.bid_start_seat,
            }),
        });
    }

    fn handle_play(&mut self, seat: Seat, card_ids: &[u8]) -> Result<Vec<GameEvent>, GameError> {
        if card_ids.is_empty() {
            return Err(GameError::IllegalMove("must play at least one card".into()));
        }

        let mut seen = [false; DECK_SIZE];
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
        let pattern = classify_pattern4(&played)?;

        if let Some(ref prev) = self.last_play
            && !pattern.beats(prev.pattern)
        {
            return Err(GameError::IllegalMove(
                "played cards do not beat the current trick".into(),
            ));
        }

        if self.last_play.is_none() {
            self.table_plays = [None, None, None, None];
        }

        self.hands[seat].retain(|c| !seen[usize::from(c.id)]);
        self.plays_count[seat] += 1;

        match pattern {
            Pattern4::HeavenlyBomb => {
                self.bomb_count += 1;
                self.multiplier = self.multiplier.saturating_mul(3);
            }
            Pattern4::Bomb { count, .. } => {
                self.bomb_count += 1;
                match count {
                    6 | 7 => self.multiplier = self.multiplier.saturating_mul(2),
                    8 => self.multiplier = self.multiplier.saturating_mul(3),
                    _ => {} // 4-card and 5-card bombs: x1 per rule90
                }
            }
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
                "multiplier": self.multiplier,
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
        let landlord_won = winner == landlord;

        let farmers_zero_plays = landlord_won
            && (0..NUM_SEATS)
                .filter(|&s| s != landlord)
                .all(|f| self.plays_count[f] == 0);
        let landlord_single_play = !landlord_won && self.plays_count[landlord] == 1;

        if farmers_zero_plays || landlord_single_play {
            self.multiplier = self.multiplier.saturating_mul(2);
        }

        let base = i32::from(self.highest_bid);
        let unit = base.saturating_mul(self.multiplier);
        let mut scores = vec![0_i32; NUM_SEATS];
        for (seat, score) in scores.iter_mut().enumerate() {
            if seat == landlord {
                *score = if landlord_won {
                    unit.saturating_mul(3)
                } else {
                    -unit.saturating_mul(3)
                };
            } else {
                *score = if landlord_won { -unit } else { unit };
            }
        }

        let winners = if landlord_won {
            vec![landlord]
        } else {
            (0..NUM_SEATS).filter(|&s| s != landlord).collect()
        };

        let reason = if farmers_zero_plays {
            "landlord_win_sweep"
        } else if landlord_single_play {
            "farmers_win_single_hand"
        } else if landlord_won {
            "landlord_win"
        } else {
            "farmers_win"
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
                "multiplier": self.multiplier,
            }),
        });
    }
    pub fn replay_view(&self) -> Doudizhu4View {
        Doudizhu4View {
            variant: "doudizhu4",
            stage: self.stage,
            current_turn: self.current_turn,
            my_seat: None,
            my_hand: None,
            hand_counts: self.hands.iter().map(Vec::len).collect(),
            landlord: self.landlord,
            highest_bid: self.highest_bid,
            bids: self.bids.to_vec(),
            doubled: vec![None; NUM_SEATS],
            kitty: Some(self.kitty.to_vec()),
            last_play: self.last_play.as_ref().map(|p| p.record.clone()),
            table_plays: self.table_plays.to_vec(),
            can_pass: false,
            multiplier: self.multiplier,
            bomb_count: self.bomb_count,
            revealed_hands: Some(self.hands.to_vec()),
            phase: self.phase(),
            outcome: self.outcome.clone(),
        }
    }
}

impl Game for Doudizhu4Game {
    type Action = Doudizhu4Action;
    type View = Doudizhu4View;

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
            (Stage::Bidding, Doudizhu4Action::Bid { score }) => self.handle_bid(seat, score),
            (_, Doudizhu4Action::Double { .. }) => Err(GameError::InvalidPhase(
                "doubling is not part of 4-player rule90".into(),
            )),
            (Stage::Playing, Doudizhu4Action::Play { card_ids }) => {
                self.handle_play(seat, &card_ids)
            }
            (Stage::Playing, Doudizhu4Action::Pass) => self.handle_pass(seat),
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
            Stage::Bidding => self.apply(seat, Doudizhu4Action::Bid { score: 0 }),
            Stage::Playing => {
                if self.last_play.is_none() {
                    let smallest = self.hands[seat]
                        .last()
                        .ok_or_else(|| GameError::IllegalMove("hand is empty".into()))?;
                    self.apply(
                        seat,
                        Doudizhu4Action::Play {
                            card_ids: vec![smallest.id],
                        },
                    )
                } else {
                    self.apply(seat, Doudizhu4Action::Pass)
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

        Doudizhu4View {
            variant: "doudizhu4",
            stage: self.stage,
            current_turn: self.current_turn,
            my_seat,
            my_hand,
            hand_counts: self.hands.iter().map(Vec::len).collect(),
            landlord: self.landlord,
            highest_bid: self.highest_bid,
            bids: self.bids.to_vec(),
            doubled: vec![None; NUM_SEATS],
            kitty,
            last_play: self.last_play.as_ref().map(|p| p.record.clone()),
            table_plays: self.table_plays.to_vec(),
            can_pass: my_seat.is_some()
                && my_seat == self.current_turn
                && self.stage == Stage::Playing
                && self.last_play.is_some(),
            multiplier: self.multiplier,
            bomb_count: self.bomb_count,
            revealed_hands,
            phase: self.phase(),
            outcome: self.outcome.clone(),
        }
    }

    fn phase(&self) -> Phase {
        match self.stage {
            Stage::Bidding => Phase::Setup,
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

/// Builds a double deck of 108 cards with unique IDs `0..108`.
pub fn double_deck_108() -> Vec<Card> {
    let base = super::doudizhu3::standard_deck_54();
    let mut deck = Vec::with_capacity(DECK_SIZE);
    deck.extend_from_slice(&base);
    for card in base {
        deck.push(Card {
            id: card.id + 54,
            rank: card.rank,
            suit: card.suit,
        });
    }
    deck
}

fn deal_shuffled<R: Rng + ?Sized>(rng: &mut R) -> ([Vec<Card>; NUM_SEATS], Vec<Card>) {
    let mut deck = double_deck_108();
    deck.shuffle(rng);
    let h0 = deck[0..CARDS_PER_HAND].to_vec();
    let h1 = deck[CARDS_PER_HAND..CARDS_PER_HAND * 2].to_vec();
    let h2 = deck[CARDS_PER_HAND * 2..CARDS_PER_HAND * 3].to_vec();
    let h3 = deck[CARDS_PER_HAND * 3..CARDS_PER_HAND * 4].to_vec();
    let kitty = deck[CARDS_PER_HAND * 4..CARDS_PER_HAND * 4 + KITTY_SIZE].to_vec();
    ([h0, h1, h2, h3], kitty)
}

fn sort_cards(cards: &mut [Card]) {
    cards.sort_by(|a, b| {
        b.rank
            .cmp(&a.rank)
            .then_with(|| a.suit.cmp(&b.suit))
            .then_with(|| a.id.cmp(&b.id))
    });
}

/// Classifies a slice of cards strictly against the Tencent QQ 4-player (`rule90`) closed pattern set.
pub fn classify_pattern4(cards: &[Card]) -> Result<Pattern4, GameError> {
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
        return Ok(Pattern4::Single {
            rank: cards[0].rank,
        });
    }

    // 2. Pair (includes 2 Small Jokers OR 2 Big Jokers; 1 Small + 1 Big Joker is forbidden)
    if len == 2 {
        if let Some(rank) = find_exact_single_rank(&counts, 2) {
            return Ok(Pattern4::Pair { rank });
        }
        return Err(GameError::IllegalMove(
            "invalid 2-card play (1 small + 1 big joker is not a rocket in 4p rule90)".into(),
        ));
    }

    // 3. Triple
    if len == 3 {
        if let Some(rank) = find_exact_single_rank(&counts, 3) {
            return Ok(Pattern4::Triple { rank });
        }
        return Err(GameError::IllegalMove("invalid 3-card play".into()));
    }

    // 4. Heavenly Bomb (all 4 jokers: 2 Small + 2 Big)
    if len == 4
        && counts[usize::from(RANK_SMALL_JOKER)] == 2
        && counts[usize::from(RANK_BIG_JOKER)] == 2
    {
        return Ok(Pattern4::HeavenlyBomb);
    }

    // 5. Bomb (4, 5, 6, 7, or 8 of a kind; no kickers)
    if (4..=8).contains(&len)
        && let Some(rank) = find_exact_single_rank(&counts, len as u8)
        && rank <= RANK_TWO
    {
        return Ok(Pattern4::Bomb {
            count: len as u8,
            rank,
        });
    }

    // 6. Triple + Pair (三带二; 5 cards)
    if len == 5 {
        let mut triple_rank = None;
        let mut pair_rank = None;
        let mut valid = true;
        for (rank, &c) in counts.iter().enumerate().skip(usize::from(RANK_MIN)) {
            match c {
                0 => {}
                3 if triple_rank.is_none() => triple_rank = Some(rank as u8),
                2 if pair_rank.is_none() => pair_rank = Some(rank as u8),
                _ => {
                    valid = false;
                    break;
                }
            }
        }
        if valid
            && let (Some(tr), Some(_pr)) = (triple_rank, pair_rank)
        {
            return Ok(Pattern4::TriplePair { rank: tr });
        }
    }

    // 7. Straight (>=5 consecutive singles in 3..=A)
    if len >= 5
        && let Some(high_rank) = detect_consecutive_exact(&counts, len, 1)
    {
        return Ok(Pattern4::Straight {
            high_rank,
            len: len as u8,
        });
    }

    // 8. Consecutive Pairs (>=3 consecutive pairs in 3..=A)
    if len >= 6
        && len.is_multiple_of(2)
        && let Some(high_rank) = detect_consecutive_exact(&counts, len / 2, 2)
    {
        return Ok(Pattern4::ConsecutivePairs {
            high_rank,
            pairs: (len / 2) as u8,
        });
    }

    // 9. Consecutive Triples / 三顺 (>=2 consecutive triples in 3..=A)
    if len >= 6
        && len.is_multiple_of(3)
        && let Some(high_rank) = detect_consecutive_exact(&counts, len / 3, 3)
    {
        return Ok(Pattern4::ConsecutiveTriples {
            high_rank,
            triples: (len / 3) as u8,
        });
    }

    // 10. Airplane + Pairs (三顺 + equal count of distinct wing pairs;
    //     wing pairs cannot include a 4-of-a-kind/Heavenly bomb or share rank with triple body)
    if len >= 10
        && len.is_multiple_of(5)
        && let Some(high_rank) = detect_airplane_pairs4(&counts, len / 5)
    {
        return Ok(Pattern4::AirplanePairs {
            high_rank,
            triples: (len / 5) as u8,
        });
    }

    Err(GameError::IllegalMove(
        "illegal pattern under 4-player rule90".into(),
    ))
}

fn find_exact_single_rank(counts: &[u8; 18], target: u8) -> Option<u8> {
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

fn detect_airplane_pairs4(counts: &[u8; 18], k: usize) -> Option<u8> {
    if k < 2 || k > usize::from(RANK_ACE - RANK_MIN + 1) {
        return None;
    }

    // Wing pairs must not share rank with the triple body (so body ranks have exact count 3),
    // must not include a 4/6/8-of-a-kind bomb (so wing ranks have exact count 2),
    // and must not include the Heavenly Bomb (2 Small + 2 Big Jokers).
    if counts[usize::from(RANK_SMALL_JOKER)] == 2 && counts[usize::from(RANK_BIG_JOKER)] == 2 {
        return None;
    }

    let mut min_triple = None;
    let mut max_triple = None;
    let mut triple_count = 0_usize;
    let mut pair_count = 0_usize;

    for (rank_usize, &c) in counts.iter().enumerate().skip(usize::from(RANK_MIN)) {
        let rank = rank_usize as u8;
        match c {
            0 => {}
            3 => {
                if rank > RANK_ACE {
                    return None;
                }
                if min_triple.is_none() {
                    min_triple = Some(rank);
                }
                max_triple = Some(rank);
                triple_count += 1;
            }
            2 => {
                pair_count += 1;
            }
            _ => return None,
        }
    }

    let (min_t, max_t) = (min_triple?, max_triple?);
    if triple_count == k
        && pair_count == k
        && usize::from(max_t - min_t + 1) == k
    {
        Some(max_t)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;
    use std::collections::HashSet;

    fn card(rank: u8, copy_idx: u8) -> Card {
        match rank {
            RANK_SMALL_JOKER => Card {
                id: 52 + copy_idx * 54,
                rank: RANK_SMALL_JOKER,
                suit: Suit::JokerSmall,
            },
            RANK_BIG_JOKER => Card {
                id: 53 + copy_idx * 54,
                rank: RANK_BIG_JOKER,
                suit: Suit::JokerBig,
            },
            r => {
                let suits = [Suit::Spade, Suit::Heart, Suit::Club, Suit::Diamond];
                let deck_offset = (copy_idx / 4) * 54;
                let suit_idx = copy_idx % 4;
                let id = deck_offset + (r - RANK_MIN) * 4 + suit_idx;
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
                let idx = seen[usize::from(r)];
                seen[usize::from(r)] += 1;
                card(r, idx)
            })
            .collect()
    }

    fn collect_card_ids_in_json(val: &Value, out: &mut HashSet<u8>) {
        match val {
            Value::Object(map) => {
                if let (Some(id), Some(_rank), Some(_suit)) = (
                    map.get("id").and_then(Value::as_u64),
                    map.get("rank"),
                    map.get("suit"),
                ) {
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
    fn deck_has_108_unique_cards_and_deal_sizes_match_rule90() {
        let deck = double_deck_108();
        assert_eq!(deck.len(), 108);
        let ids: HashSet<u8> = deck.iter().map(|c| c.id).collect();
        assert_eq!(ids.len(), 108);

        let game = Doudizhu4Game::new();
        for hand in &game.hands {
            assert_eq!(hand.len(), 25);
        }
        assert_eq!(game.kitty.len(), 8);
        assert_eq!(game.phase(), Phase::Setup);
    }

    #[test]
    fn classify_all_legal_rule90_patterns() {
        assert_eq!(
            classify_pattern4(&cards_from_ranks(&[17])).unwrap(),
            Pattern4::Single { rank: 17 }
        );
        // 2 Small Jokers and 2 Big Jokers are valid pairs!
        assert_eq!(
            classify_pattern4(&cards_from_ranks(&[16, 16])).unwrap(),
            Pattern4::Pair { rank: 16 }
        );
        assert_eq!(
            classify_pattern4(&cards_from_ranks(&[17, 17])).unwrap(),
            Pattern4::Pair { rank: 17 }
        );
        assert_eq!(
            classify_pattern4(&cards_from_ranks(&[8, 8, 8])).unwrap(),
            Pattern4::Triple { rank: 8 }
        );
        assert_eq!(
            classify_pattern4(&cards_from_ranks(&[8, 8, 8, 16, 16])).unwrap(),
            Pattern4::TriplePair { rank: 8 }
        );
        assert_eq!(
            classify_pattern4(&cards_from_ranks(&[10, 11, 12, 13, 14])).unwrap(),
            Pattern4::Straight {
                high_rank: 14,
                len: 5
            }
        );
        assert_eq!(
            classify_pattern4(&cards_from_ranks(&[5, 5, 6, 6, 7, 7])).unwrap(),
            Pattern4::ConsecutivePairs {
                high_rank: 7,
                pairs: 3
            }
        );
        assert_eq!(
            classify_pattern4(&cards_from_ranks(&[9, 9, 9, 10, 10, 10])).unwrap(),
            Pattern4::ConsecutiveTriples {
                high_rank: 10,
                triples: 2
            }
        );
        assert_eq!(
            classify_pattern4(&cards_from_ranks(&[3, 3, 3, 4, 4, 4, 15, 15, 16, 16])).unwrap(),
            Pattern4::AirplanePairs {
                high_rank: 4,
                triples: 2
            }
        );
        for count in 4_u8..=8 {
            let ranks = vec![7_u8; usize::from(count)];
            assert_eq!(
                classify_pattern4(&cards_from_ranks(&ranks)).unwrap(),
                Pattern4::Bomb { count, rank: 7 }
            );
        }
        assert_eq!(
            classify_pattern4(&cards_from_ranks(&[16, 16, 17, 17])).unwrap(),
            Pattern4::HeavenlyBomb
        );
    }

    #[test]
    fn strictly_forbids_illegal_rule90_patterns() {
        // Triple+Single (三带一)
        assert!(classify_pattern4(&cards_from_ranks(&[6, 6, 6, 7])).is_err());
        // Four+Two Singles & Four+Two Pairs (四带二)
        assert!(classify_pattern4(&cards_from_ranks(&[6, 6, 6, 6, 7, 8])).is_err());
        assert!(classify_pattern4(&cards_from_ranks(&[6, 6, 6, 6, 7, 7, 8, 8])).is_err());
        // Airplane+Singles
        assert!(classify_pattern4(&cards_from_ranks(&[3, 3, 3, 4, 4, 4, 7, 8])).is_err());
        // Rocket of 1 Small + 1 Big Joker
        assert!(classify_pattern4(&cards_from_ranks(&[16, 17])).is_err());
        // Bombs with kickers
        assert!(classify_pattern4(&cards_from_ranks(&[9, 9, 9, 9, 10])).is_err());
        assert!(classify_pattern4(&cards_from_ranks(&[9, 9, 9, 9, 9, 10, 10])).is_err());
        // Consecutive Bombs (连炸)
        assert!(classify_pattern4(&cards_from_ranks(&[5, 5, 5, 5, 6, 6, 6, 6])).is_err());
        // Airplane+Pairs with 4-of-a-kind bomb in wings
        assert!(
            classify_pattern4(&cards_from_ranks(&[3, 3, 3, 4, 4, 4, 9, 9, 9, 9])).is_err()
        );
        // Airplane+Pairs with wing pair sharing rank with triple body
        assert!(
            classify_pattern4(&cards_from_ranks(&[3, 3, 3, 3, 3, 4, 4, 4, 9, 9])).is_err()
        );
        // Airplane+Pairs with Heavenly Bomb in wings
        assert!(
            classify_pattern4(&cards_from_ranks(&[3, 3, 3, 4, 4, 4, 16, 16, 17, 17])).is_err()
        );
        // 2 in Straight / ConsecutivePairs / ConsecutiveTriples
        assert!(classify_pattern4(&cards_from_ranks(&[11, 12, 13, 14, 15])).is_err());
        assert!(classify_pattern4(&cards_from_ranks(&[13, 13, 14, 14, 15, 15])).is_err());
        assert!(classify_pattern4(&cards_from_ranks(&[14, 14, 14, 15, 15, 15])).is_err());
    }

    #[test]
    fn bomb_and_heavenly_bomb_comparison_hierarchy() {
        let heavenly = Pattern4::HeavenlyBomb;
        let bomb8_3 = Pattern4::Bomb { count: 8, rank: 3 };
        let bomb5_3 = Pattern4::Bomb { count: 5, rank: 3 };
        let bomb4_2 = Pattern4::Bomb { count: 4, rank: 15 };
        let pair_bj = Pattern4::Pair { rank: 17 };
        let pair_sj = Pattern4::Pair { rank: 16 };

        assert!(heavenly.beats(bomb8_3));
        assert!(!bomb8_3.beats(heavenly));
        // More cards wins first: 5-card bomb of 3s beats 4-card bomb of 2s!
        assert!(bomb5_3.beats(bomb4_2));
        assert!(!bomb4_2.beats(bomb5_3));
        assert!(bomb4_2.beats(pair_bj));
        assert!(pair_bj.beats(pair_sj));
    }

    #[test]
    fn three_consecutive_all_pass_rounds_voids_match() {
        let mut game = Doudizhu4Game::new();
        for round in 0..3 {
            for _ in 0..4 {
                let turn = game.current_turn().unwrap();
                game.apply(turn, Doudizhu4Action::Bid { score: 0 }).unwrap();
            }
            if round < 2 {
                assert_eq!(game.stage, Stage::Bidding);
                assert_eq!(game.phase(), Phase::Setup);
            }
        }
        assert_eq!(game.stage, Stage::Finished);
        assert_eq!(game.phase(), Phase::Finished);
        let outcome = game.outcome().unwrap();
        assert!(outcome.voided);
        assert!(outcome.scores.is_none());
        assert!(outcome.winners.is_empty());
        assert_eq!(outcome.reason, "three_all_pass_rounds");
    }

    #[test]
    fn landlord_gets_33_cards_and_direct_playing_transition() {
        let deck = double_deck_108();
        let mut game = Doudizhu4Game::from_deal(
            [
                deck[0..25].to_vec(),
                deck[25..50].to_vec(),
                deck[50..75].to_vec(),
                deck[75..100].to_vec(),
            ],
            deck[100..108].to_vec(),
            2,
        );
        // Seat 2 bids 1, Seat 3 bids 2, Seat 0 passes, Seat 1 passes -> Seat 3 wins landlord
        game.apply(2, Doudizhu4Action::Bid { score: 1 }).unwrap();
        game.apply(3, Doudizhu4Action::Bid { score: 2 }).unwrap();
        game.apply(0, Doudizhu4Action::Bid { score: 0 }).unwrap();
        game.apply(1, Doudizhu4Action::Bid { score: 0 }).unwrap();

        assert_eq!(game.stage, Stage::Playing);
        assert_eq!(game.phase(), Phase::Playing);
        assert_eq!(game.landlord, Some(3));
        assert_eq!(game.current_turn(), Some(3));
        assert_eq!(game.hands[3].len(), 33);
        assert_eq!(game.view(Viewer::Spectator).kitty.unwrap().len(), 8);
    }

    #[test]
    fn multipliers_stack_and_settlement_is_zero_sum() {
        // Landlord (seat 0) plays a 6-card bomb (x2), then a Heavenly Bomb (x3),
        // farmers play 0 cards (sweep x2) -> total multiplier = 1 * 2 * 3 * 2 = 12.
        // Bid = 2 -> unit = 24 -> landlord +72, each farmer -24.
        let bomb6 = cards_from_ranks(&[5, 5, 5, 5, 5, 5]);
        let hbomb = cards_from_ranks(&[16, 16, 17, 17]);
        let mut seat0_hand = bomb6.clone();
        seat0_hand.extend_from_slice(&hbomb[0..2]); // 2 Small Jokers in hand
        let kitty = vec![
            hbomb[2],
            hbomb[3],
            card(3, 0),
            card(3, 1),
            card(3, 2),
            card(3, 3),
            card(4, 0),
            card(4, 1),
        ]; // 2 Big Jokers + 4-card bomb of 3s (x1) + pair of 4s

        let mut game = Doudizhu4Game::from_deal(
            [
                seat0_hand,
                vec![card(6, 0)],
                vec![card(7, 0)],
                vec![card(8, 0)],
            ],
            kitty,
            0,
        );

        // Seat 0 bids 2, others pass
        game.apply(0, Doudizhu4Action::Bid { score: 2 }).unwrap();
        game.apply(1, Doudizhu4Action::Bid { score: 0 }).unwrap();
        game.apply(2, Doudizhu4Action::Bid { score: 0 }).unwrap();
        game.apply(3, Doudizhu4Action::Bid { score: 0 }).unwrap();

        // 1) Seat 0 plays 4-card bomb of 3s (x1)
        let b4_ids: Vec<u8> = (0..4).map(|i| card(3, i).id).collect();
        game.apply(0, Doudizhu4Action::Play { card_ids: b4_ids }).unwrap();
        assert_eq!(game.multiplier, 1);
        for s in 1..4 {
            game.apply(s, Doudizhu4Action::Pass).unwrap();
        }

        // 2) Seat 0 plays 6-card bomb of 5s (x2)
        let b6_ids: Vec<u8> = bomb6.iter().map(|c| c.id).collect();
        game.apply(0, Doudizhu4Action::Play { card_ids: b6_ids }).unwrap();
        assert_eq!(game.multiplier, 2);
        for s in 1..4 {
            game.apply(s, Doudizhu4Action::Pass).unwrap();
        }

        // 3) Seat 0 plays Heavenly Bomb (x3 -> mult 6)
        let hb_ids: Vec<u8> = hbomb.iter().map(|c| c.id).collect();
        game.apply(0, Doudizhu4Action::Play { card_ids: hb_ids }).unwrap();
        assert_eq!(game.multiplier, 6);
        for s in 1..4 {
            game.apply(s, Doudizhu4Action::Pass).unwrap();
        }

        // 4) Seat 0 plays pair of 4s to empty hand -> farmers played 0 cards (x2 -> mult 12)
        game.apply(
            0,
            Doudizhu4Action::Play {
                card_ids: vec![card(4, 0).id, card(4, 1).id],
            },
        )
        .unwrap();

        assert_eq!(game.phase(), Phase::Finished);
        let outcome = game.outcome().unwrap();
        assert_eq!(outcome.winners, vec![0]);
        assert_eq!(outcome.reason, "landlord_win_sweep");
        assert_eq!(game.multiplier, 12);
        let scores = outcome.scores.unwrap();
        assert_eq!(scores, vec![72, -24, -24, -24]);
        assert_eq!(scores.iter().sum::<i32>(), 0);
    }

    #[test]
    fn farmers_win_when_landlord_played_only_one_hand_doubles_score() {
        let mut game = Doudizhu4Game::from_deal(
            [
                vec![card(3, 0)],
                vec![card(4, 0)], // seat 1 immediately beats 3 and empties!
                vec![card(5, 0)],
                vec![card(6, 0)],
            ],
            vec![
                card(7, 0),
                card(8, 0),
                card(9, 0),
                card(10, 0),
                card(11, 0),
                card(12, 0),
                card(13, 0),
                card(14, 0),
            ],
            0,
        );

        game.apply(0, Doudizhu4Action::Bid { score: 3 }).unwrap();
        game.apply(0, Doudizhu4Action::Play { card_ids: vec![card(3, 0).id] }).unwrap();
        game.apply(1, Doudizhu4Action::Play { card_ids: vec![card(4, 0).id] }).unwrap();

        let outcome = game.outcome().unwrap();
        assert_eq!(outcome.winners, vec![1, 2, 3]);
        assert_eq!(outcome.reason, "farmers_win_single_hand");
        // bid = 3, mult = 2 -> unit = 6 -> landlord -18, each farmer +6
        let scores = outcome.scores.unwrap();
        assert_eq!(scores, vec![-18, 6, 6, 6]);
        assert_eq!(scores.iter().sum::<i32>(), 0);
    }

    #[test]
    fn timeout_and_disconnect_timeout_behavior() {
        let mut game = Doudizhu4Game::from_deal(
            [
                vec![card(3, 0), card(15, 0)],
                vec![card(4, 0), card(14, 0)],
                vec![card(5, 0), card(13, 0)],
                vec![card(6, 0), card(12, 0)],
            ],
            vec![
                card(7, 0),
                card(7, 1),
                card(8, 0),
                card(8, 1),
                card(9, 0),
                card(9, 1),
                card(10, 0),
                card(10, 1),
            ],
            0,
        );

        game.on_timeout(0).unwrap();
        assert_eq!(game.bids[0], Some(0));
        game.apply(1, Doudizhu4Action::Bid { score: 3 }).unwrap();
        assert_eq!(game.stage, Stage::Playing);
        assert_eq!(game.current_turn(), Some(1));

        // Leading timeout plays smallest single card (rank 4)
        game.on_timeout(1).unwrap();
        assert_eq!(game.last_play.as_ref().unwrap().record.cards, vec![card(4, 0)]);

        // Following timeout passes
        game.on_timeout(2).unwrap();
        assert!(game.table_plays[2].as_ref().unwrap().passed);

        // Disconnect timeout voids match
        game.on_disconnect_timeout(3).unwrap();
        assert_eq!(game.phase(), Phase::Finished);
        let outcome = game.outcome().unwrap();
        assert!(outcome.voided);
        assert!(outcome.scores.is_none());
    }

    #[test]
    fn hidden_info_json_never_leaks_opponent_or_unrevealed_cards() {
        let game = Doudizhu4Game::new();

        let seat_ids: Vec<HashSet<u8>> = (0..4)
            .map(|s| game.hands[s].iter().map(|c| c.id).collect())
            .collect();
        let kitty_ids: HashSet<u8> = game.kitty.iter().map(|c| c.id).collect();

        // Bidding: each player sees ONLY their own 25 cards; kitty and revealed_hands are null.
        for seat in 0..4 {
            let view_json = serde_json::to_value(game.view(Viewer::Player { seat })).unwrap();
            assert!(view_json["kitty"].is_null());
            assert!(view_json["revealed_hands"].is_null());
            let mut found = HashSet::new();
            collect_card_ids_in_json(&view_json, &mut found);
            assert_eq!(found, seat_ids[seat]);
            for (other, other_ids) in seat_ids.iter().enumerate() {
                if other != seat {
                    assert!(found.is_disjoint(other_ids));
                }
            }
            assert!(found.is_disjoint(&kitty_ids));
        }

        // Spectator during bidding: ZERO cards in JSON.
        let spec_json = serde_json::to_value(game.view(Viewer::Spectator)).unwrap();
        assert!(spec_json["my_hand"].is_null());
        assert!(spec_json["my_seat"].is_null());
        assert!(spec_json["kitty"].is_null());
        assert!(spec_json["revealed_hands"].is_null());
        let mut spec_found = HashSet::new();
        collect_card_ids_in_json(&spec_json, &mut spec_found);
        assert!(spec_found.is_empty());

        // Advance to Playing: kitty revealed, opponent hands still strictly hidden.
        let mut playing = game;
        let first = playing.current_turn().unwrap();
        playing.apply(first, Doudizhu4Action::Bid { score: 3 }).unwrap();
        assert_eq!(playing.phase(), Phase::Playing);

        let farmer = (first + 1) % 4;
        let farmer_json = serde_json::to_value(playing.view(Viewer::Player { seat: farmer })).unwrap();
        assert!(farmer_json["revealed_hands"].is_null());
        let mut farmer_found = HashSet::new();
        collect_card_ids_in_json(&farmer_json, &mut farmer_found);
        let farmer_expected: HashSet<u8> = playing.hands[farmer]
            .iter()
            .chain(playing.kitty.iter())
            .map(|c| c.id)
            .collect();
        assert_eq!(farmer_found, farmer_expected);
        for (other, other_ids) in seat_ids.iter().enumerate() {
            if other != farmer && other != first {
                assert!(farmer_found.is_disjoint(other_ids));
            }
        }
        // Also ensure landlord's original 25 non-kitty cards are NOT leaked to farmer!
        assert!(farmer_found.is_disjoint(&seat_ids[first]));

        // Spectator during Playing sees ONLY the 8 revealed kitty cards.
        let spec_playing_json = serde_json::to_value(playing.view(Viewer::Spectator)).unwrap();
        assert!(spec_playing_json["my_hand"].is_null());
        let mut spec_playing_found = HashSet::new();
        collect_card_ids_in_json(&spec_playing_json, &mut spec_playing_found);
        assert_eq!(spec_playing_found, kitty_ids);
    }

    #[test]
    fn wire_action_deserialization_and_view_contract_keys() {
        let bid: Doudizhu4Action =
            serde_json::from_str(r#"{"action":"bid","score":3}"#).unwrap();
        assert!(matches!(bid, Doudizhu4Action::Bid { score: 3 }));

        let play: Doudizhu4Action =
            serde_json::from_str(r#"{"action":"play","card_ids":[0,54]}"#).unwrap();
        assert!(matches!(play, Doudizhu4Action::Play { card_ids } if card_ids == vec![0, 54]));

        let pass: Doudizhu4Action = serde_json::from_str(r#"{"action":"pass"}"#).unwrap();
        assert!(matches!(pass, Doudizhu4Action::Pass));

        let game = Doudizhu4Game::new();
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
        assert_eq!(obj["variant"], "doudizhu4");
    }

    #[test]
    fn trick_requires_three_passes_and_bomb_multipliers_match_rule90() {
        let bomb5 = cards_from_ranks(&[4, 4, 4, 4, 4]);
        let bomb7 = cards_from_ranks(&[6, 6, 6, 6, 6, 6, 6]);
        let bomb8 = cards_from_ranks(&[8, 8, 8, 8, 8, 8, 8, 8]);

        let mut h0 = bomb5.clone();
        h0.extend_from_slice(&bomb7);
        let mut h1 = bomb8.clone();
        h1.push(card(15, 0));

        let mut game = Doudizhu4Game::from_deal(
            [h0, h1, vec![card(3, 0)], vec![card(3, 1)]],
            vec![
                card(9, 0),
                card(10, 0),
                card(11, 0),
                card(12, 0),
                card(13, 0),
                card(14, 0),
                card(15, 1),
                card(15, 2),
            ],
            0,
        );

        game.apply(0, Doudizhu4Action::Bid { score: 3 }).unwrap();
        // Doubling is rejected in 4p rule90
        assert!(game.apply(0, Doudizhu4Action::Double { double: true }).is_err());

        // Seat 0 plays 5-card bomb (x1)
        let b5_ids: Vec<u8> = bomb5.iter().map(|c| c.id).collect();
        game.apply(0, Doudizhu4Action::Play { card_ids: b5_ids }).unwrap();
        assert_eq!(game.multiplier, 1);

        // Two passes do NOT clear the trick in 4p; three passes DO!
        game.apply(1, Doudizhu4Action::Pass).unwrap();
        game.apply(2, Doudizhu4Action::Pass).unwrap();
        assert!(game.view(Viewer::Player { seat: 3 }).can_pass);
        game.apply(3, Doudizhu4Action::Pass).unwrap();
        assert!(!game.view(Viewer::Player { seat: 0 }).can_pass);
        assert_eq!(game.current_turn(), Some(0));

        // Seat 0 plays 7-card bomb (x2 -> mult 2), Seat 1 beats with 8-card bomb (x3 -> mult 6)
        let b7_ids: Vec<u8> = bomb7.iter().map(|c| c.id).collect();
        game.apply(0, Doudizhu4Action::Play { card_ids: b7_ids }).unwrap();
        assert_eq!(game.multiplier, 2);

        let b8_ids: Vec<u8> = bomb8.iter().map(|c| c.id).collect();
        game.apply(1, Doudizhu4Action::Play { card_ids: b8_ids }).unwrap();
        assert_eq!(game.multiplier, 6);
        assert_eq!(game.bomb_count, 3);
    }
}
