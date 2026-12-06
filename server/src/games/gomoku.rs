use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::games::{Game, GameError, GameEvent, GameOutcome, Phase, Seat, Viewer};

pub const BOARD_SIZE: usize = 15;
const TOTAL_CELLS: usize = BOARD_SIZE * BOARD_SIZE;
const WIN_LENGTH: usize = 5;
const MAX_DRAW_OFFERS_PER_SEAT: u8 = 10;

const DIRECTIONS: [(isize, isize); 4] = [(0, 1), (1, 0), (1, 1), (1, -1)];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct GomokuLastMove {
    pub row: usize,
    pub col: usize,
    pub seat: Seat,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum GomokuAction {
    Place { row: usize, col: usize },
    Pass,
    Resign,
    OfferDraw,
    RespondDraw { accept: bool },
}

#[derive(Debug, Clone, Serialize)]
pub struct GomokuView {
    pub board: [[Option<Seat>; BOARD_SIZE]; BOARD_SIZE],
    pub current_turn: Option<Seat>,
    pub last_move: Option<GomokuLastMove>,
    pub winning_line: Option<Vec<[usize; 2]>>,
    pub move_count: usize,
    pub draw_offer_from: Option<Seat>,
    pub phase: Phase,
    pub outcome: Option<GameOutcome>,
}

#[derive(Debug, Clone)]
pub struct GomokuGame {
    board: [[Option<Seat>; BOARD_SIZE]; BOARD_SIZE],
    current_turn: Seat,
    last_move: Option<GomokuLastMove>,
    winning_line: Option<Vec<[usize; 2]>>,
    move_count: usize,
    stone_count: usize,
    consecutive_passes: u8,
    draw_offer_from: Option<Seat>,
    draw_offers_made: [u8; 2],
    phase: Phase,
    outcome: Option<GameOutcome>,
}

impl Default for GomokuGame {
    fn default() -> Self {
        Self::new()
    }
}

impl GomokuGame {
    pub fn new() -> Self {
        Self {
            board: [[None; BOARD_SIZE]; BOARD_SIZE],
            current_turn: 0,
            last_move: None,
            winning_line: None,
            move_count: 0,
            stone_count: 0,
            consecutive_passes: 0,
            draw_offer_from: None,
            draw_offers_made: [0; 2],
            phase: Phase::Playing,
            outcome: None,
        }
    }

    fn validate_seat(seat: Seat) -> Result<(), GameError> {
        if seat < 2 {
            Ok(())
        } else {
            Err(GameError::InvalidSeat(seat))
        }
    }

    fn ensure_playing(&self) -> Result<(), GameError> {
        match self.phase {
            Phase::Playing => Ok(()),
            Phase::Finished => Err(GameError::AlreadyFinished),
            Phase::Setup => Err(GameError::InvalidPhase("game is in setup phase".into())),
        }
    }

    fn find_winning_line(&self, row: usize, col: usize, seat: Seat) -> Option<Vec<[usize; 2]>> {
        let mut best: Option<Vec<[usize; 2]>> = None;

        for (dr, dc) in DIRECTIONS {
            let mut neg = Vec::new();
            let mut r = row as isize - dr;
            let mut c = col as isize - dc;
            while in_bounds(r, c) && self.board[r as usize][c as usize] == Some(seat) {
                neg.push([r as usize, c as usize]);
                r -= dr;
                c -= dc;
            }
            neg.reverse();

            let mut line = neg;
            line.push([row, col]);

            let mut r = row as isize + dr;
            let mut c = col as isize + dc;
            while in_bounds(r, c) && self.board[r as usize][c as usize] == Some(seat) {
                line.push([r as usize, c as usize]);
                r += dr;
                c += dc;
            }

            if line.len() >= WIN_LENGTH {
                let replace = best.as_ref().is_none_or(|b| line.len() > b.len());
                if replace {
                    best = Some(line);
                }
            }
        }

        best
    }

    fn finish_with(&mut self, outcome: GameOutcome, events: &mut Vec<GameEvent>) {
        self.phase = Phase::Finished;
        self.draw_offer_from = None;
        let payload = serde_json::to_value(&outcome).unwrap_or(Value::Null);
        self.outcome = Some(outcome);
        events.push(GameEvent {
            kind: "game_over".into(),
            payload,
        });
    }

    fn finish_timeout(&mut self, seat: Seat, event_kind: &str, reason: &str) -> Result<Vec<GameEvent>, GameError> {
        Self::validate_seat(seat)?;
        self.ensure_playing()?;

        let winner = 1 - seat;
        let mut events = vec![GameEvent {
            kind: event_kind.into(),
            payload: json!({ "seat": seat, "winner": winner }),
        }];
        self.finish_with(
            GameOutcome {
                winners: vec![winner],
                is_draw: false,
                voided: false,
                reason: reason.into(),
                scores: None,
            },
            &mut events,
        );
        Ok(events)
    }
}

fn in_bounds(row: isize, col: isize) -> bool {
    (0..BOARD_SIZE as isize).contains(&row) && (0..BOARD_SIZE as isize).contains(&col)
}

impl Game for GomokuGame {
    type Action = GomokuAction;
    type View = GomokuView;

    fn apply(&mut self, seat: Seat, action: Self::Action) -> Result<Vec<GameEvent>, GameError> {
        Self::validate_seat(seat)?;
        self.ensure_playing()?;

        match action {
            GomokuAction::Place { row, col } => {
                if seat != self.current_turn {
                    return Err(GameError::NotYourTurn);
                }
                if row >= BOARD_SIZE || col >= BOARD_SIZE {
                    return Err(GameError::IllegalMove(format!(
                        "coordinates ({row}, {col}) out of bounds"
                    )));
                }
                if self.board[row][col].is_some() {
                    return Err(GameError::IllegalMove(format!(
                        "cell ({row}, {col}) is already occupied"
                    )));
                }

                self.board[row][col] = Some(seat);
                self.last_move = Some(GomokuLastMove { row, col, seat });
                self.move_count += 1;
                self.stone_count += 1;
                self.consecutive_passes = 0;
                self.draw_offer_from = None;

                let mut events = vec![GameEvent {
                    kind: "place".into(),
                    payload: json!({ "seat": seat, "row": row, "col": col }),
                }];

                if let Some(line) = self.find_winning_line(row, col, seat) {
                    self.winning_line = Some(line);
                    self.finish_with(
                        GameOutcome {
                            winners: vec![seat],
                            is_draw: false,
                            voided: false,
                            reason: "five_in_a_row".into(),
                            scores: None,
                        },
                        &mut events,
                    );
                } else if self.stone_count >= TOTAL_CELLS {
                    self.finish_with(
                        GameOutcome {
                            winners: vec![],
                            is_draw: true,
                            voided: false,
                            reason: "board_full".into(),
                            scores: None,
                        },
                        &mut events,
                    );
                } else {
                    self.current_turn = 1 - seat;
                }

                Ok(events)
            }

            GomokuAction::Pass => {
                if seat != self.current_turn {
                    return Err(GameError::NotYourTurn);
                }

                self.move_count += 1;
                self.consecutive_passes += 1;
                self.draw_offer_from = None;

                let mut events = vec![GameEvent {
                    kind: "pass".into(),
                    payload: json!({
                        "seat": seat,
                        "consecutive_passes": self.consecutive_passes,
                    }),
                }];

                if self.consecutive_passes >= 2 {
                    self.finish_with(
                        GameOutcome {
                            winners: vec![],
                            is_draw: true,
                            voided: false,
                            reason: "double_pass".into(),
                            scores: None,
                        },
                        &mut events,
                    );
                } else {
                    self.current_turn = 1 - seat;
                }

                Ok(events)
            }

            GomokuAction::Resign => {
                let winner = 1 - seat;
                let mut events = vec![GameEvent {
                    kind: "resign".into(),
                    payload: json!({ "seat": seat, "winner": winner }),
                }];
                self.finish_with(
                    GameOutcome {
                        winners: vec![winner],
                        is_draw: false,
                        voided: false,
                        reason: "resign".into(),
                        scores: None,
                    },
                    &mut events,
                );
                Ok(events)
            }

            GomokuAction::OfferDraw => {
                if self.draw_offer_from == Some(seat) {
                    return Err(GameError::IllegalMove("draw already offered by you".into()));
                }
                if self.draw_offer_from.is_some() {
                    return Err(GameError::IllegalMove(
                        "opponent already offered a draw; respond with respond_draw".into(),
                    ));
                }
                if self.draw_offers_made[seat] >= MAX_DRAW_OFFERS_PER_SEAT {
                    return Err(GameError::IllegalMove("draw offer limit reached".into()));
                }
                self.draw_offers_made[seat] += 1;
                self.draw_offer_from = Some(seat);
                Ok(vec![GameEvent {
                    kind: "draw_offered".into(),
                    payload: json!({ "seat": seat }),
                }])
            }

            GomokuAction::RespondDraw { accept } => {
                match self.draw_offer_from {
                    None => {
                        return Err(GameError::IllegalMove("no pending draw offer".into()));
                    }
                    Some(from) if from == seat => {
                        return Err(GameError::IllegalMove(
                            "cannot respond to your own draw offer".into(),
                        ));
                    }
                    Some(_) => {}
                }

                self.draw_offer_from = None;
                if accept {
                    let mut events = vec![GameEvent {
                        kind: "draw_accepted".into(),
                        payload: json!({ "seat": seat }),
                    }];
                    self.finish_with(
                        GameOutcome {
                            winners: vec![],
                            is_draw: true,
                            voided: false,
                            reason: "agreement".into(),
                            scores: None,
                        },
                        &mut events,
                    );
                    Ok(events)
                } else {
                    Ok(vec![GameEvent {
                        kind: "draw_declined".into(),
                        payload: json!({ "seat": seat }),
                    }])
                }
            }
        }
    }

    fn on_timeout(&mut self, seat: Seat) -> Result<Vec<GameEvent>, GameError> {
        self.finish_timeout(seat, "timeout", "timeout")
    }

    fn on_disconnect_timeout(&mut self, seat: Seat) -> Result<Vec<GameEvent>, GameError> {
        self.finish_timeout(seat, "disconnect_timeout", "disconnect_timeout")
    }

    fn view(&self, _viewer: Viewer) -> Self::View {
        GomokuView {
            board: self.board,
            current_turn: self.current_turn(),
            last_move: self.last_move,
            winning_line: self.winning_line.clone(),
            move_count: self.move_count,
            draw_offer_from: self.draw_offer_from,
            phase: self.phase,
            outcome: self.outcome.clone(),
        }
    }

    fn phase(&self) -> Phase {
        self.phase
    }

    fn current_turn(&self) -> Option<Seat> {
        if self.phase == Phase::Playing {
            Some(self.current_turn)
        } else {
            None
        }
    }

    fn outcome(&self) -> Option<GameOutcome> {
        self.outcome.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(game: &mut GomokuGame, seat: Seat, row: usize, col: usize) -> Result<Vec<GameEvent>, GameError> {
        game.apply(seat, GomokuAction::Place { row, col })
    }

    #[test]
    fn initial_state_and_view_contract() {
        let game = GomokuGame::new();
        assert_eq!(game.phase(), Phase::Playing);
        assert_eq!(game.current_turn(), Some(0));
        assert!(game.outcome().is_none());

        let view = game.view(Viewer::Spectator);
        let v = serde_json::to_value(&view).unwrap();
        assert_eq!(v["board"].as_array().unwrap().len(), 15);
        assert_eq!(v["board"][0].as_array().unwrap().len(), 15);
        assert_eq!(v["current_turn"], 0);
        assert!(v["last_move"].is_null());
        assert!(v["winning_line"].is_null());
        assert_eq!(v["move_count"], 0);
        assert!(v["draw_offer_from"].is_null());
        assert_eq!(v["phase"], "playing");
        assert!(v["outcome"].is_null());
    }

    #[test]
    fn action_json_deserialization_matches_contract() {
        let place_act: GomokuAction =
            serde_json::from_value(json!({"action": "place", "row": 7, "col": 7})).unwrap();
        assert!(matches!(place_act, GomokuAction::Place { row: 7, col: 7 }));

        let pass_act: GomokuAction = serde_json::from_value(json!({"action": "pass"})).unwrap();
        assert!(matches!(pass_act, GomokuAction::Pass));

        let resign_act: GomokuAction = serde_json::from_value(json!({"action": "resign"})).unwrap();
        assert!(matches!(resign_act, GomokuAction::Resign));

        let offer_act: GomokuAction =
            serde_json::from_value(json!({"action": "offer_draw"})).unwrap();
        assert!(matches!(offer_act, GomokuAction::OfferDraw));

        let resp_act: GomokuAction =
            serde_json::from_value(json!({"action": "respond_draw", "accept": true})).unwrap();
        assert!(matches!(resp_act, GomokuAction::RespondDraw { accept: true }));
    }

    #[test]
    fn five_in_a_row_horizontal_wins() {
        let mut game = GomokuGame::new();
        for c in 0..4 {
            place(&mut game, 0, 7, 3 + c).unwrap();
            place(&mut game, 1, 8, 3 + c).unwrap();
        }
        place(&mut game, 0, 7, 7).unwrap();

        assert_eq!(game.phase(), Phase::Finished);
        let outcome = game.outcome().unwrap();
        assert_eq!(outcome.winners, vec![0]);
        assert!(!outcome.is_draw);
        let view = game.view(Viewer::Player { seat: 0 });
        assert_eq!(
            view.winning_line,
            Some(vec![[7, 3], [7, 4], [7, 5], [7, 6], [7, 7]])
        );
    }

    #[test]
    fn five_in_a_row_vertical_wins() {
        let mut game = GomokuGame::new();
        for r in 0..4 {
            place(&mut game, 0, 2 + r, 5).unwrap();
            place(&mut game, 1, 2 + r, 6).unwrap();
        }
        place(&mut game, 0, 6, 5).unwrap();

        assert_eq!(game.phase(), Phase::Finished);
        let outcome = game.outcome().unwrap();
        assert_eq!(outcome.winners, vec![0]);
        assert_eq!(
            game.view(Viewer::Spectator).winning_line,
            Some(vec![[2, 5], [3, 5], [4, 5], [5, 5], [6, 5]])
        );
    }

    #[test]
    fn five_in_a_row_main_diagonal_wins() {
        let mut game = GomokuGame::new();
        // White (seat 1) wins on main diagonal
        place(&mut game, 0, 0, 14).unwrap();
        for i in 0..4 {
            place(&mut game, 1, 1 + i, 1 + i).unwrap();
            place(&mut game, 0, 0, i).unwrap();
        }
        place(&mut game, 1, 5, 5).unwrap();

        assert_eq!(game.phase(), Phase::Finished);
        let outcome = game.outcome().unwrap();
        assert_eq!(outcome.winners, vec![1]);
        assert_eq!(
            game.view(Viewer::Spectator).winning_line,
            Some(vec![[1, 1], [2, 2], [3, 3], [4, 4], [5, 5]])
        );
    }

    #[test]
    fn five_in_a_row_anti_diagonal_wins() {
        let mut game = GomokuGame::new();
        for i in 0..4 {
            place(&mut game, 0, 2 + i, 10 - i).unwrap();
            place(&mut game, 1, 14, i).unwrap();
        }
        place(&mut game, 0, 6, 6).unwrap();

        assert_eq!(game.phase(), Phase::Finished);
        let outcome = game.outcome().unwrap();
        assert_eq!(outcome.winners, vec![0]);
        assert_eq!(
            game.view(Viewer::Spectator).winning_line,
            Some(vec![[2, 10], [3, 9], [4, 8], [5, 7], [6, 6]])
        );
    }

    #[test]
    fn six_in_a_row_overline_wins_in_free_rules() {
        let mut game = GomokuGame::new();
        // Place at cols 2, 3, 4 and 6, 7, then bridge at col 5 -> 6 in a row!
        let black_cols = [2, 3, 4, 6, 7];
        for (i, &c) in black_cols.iter().enumerate() {
            place(&mut game, 0, 5, c).unwrap();
            // Spread White stones so White does not form 5 in a row
            place(&mut game, 1, 10 + (i / 2) * 2, (i % 2) * 5).unwrap();
        }
        assert_eq!(game.phase(), Phase::Playing);

        place(&mut game, 0, 5, 5).unwrap();
        assert_eq!(game.phase(), Phase::Finished);
        let outcome = game.outcome().unwrap();
        assert_eq!(outcome.winners, vec![0]);
        assert!(!outcome.is_draw);
        assert_eq!(
            game.view(Viewer::Spectator).winning_line,
            Some(vec![[5, 2], [5, 3], [5, 4], [5, 5], [5, 6], [5, 7]])
        );
    }

    #[test]
    fn rejects_occupied_oob_wrong_turn_and_invalid_seat() {
        let mut game = GomokuGame::new();
        // Wrong turn
        assert!(matches!(place(&mut game, 1, 7, 7), Err(GameError::NotYourTurn)));
        // Invalid seat
        assert!(matches!(place(&mut game, 2, 7, 7), Err(GameError::InvalidSeat(2))));
        // Out of bounds
        assert!(matches!(place(&mut game, 0, 15, 0), Err(GameError::IllegalMove(_))));
        assert!(matches!(place(&mut game, 0, 0, 15), Err(GameError::IllegalMove(_))));

        // Valid move
        place(&mut game, 0, 7, 7).unwrap();
        // Occupied cell
        assert!(matches!(place(&mut game, 1, 7, 7), Err(GameError::IllegalMove(_))));
        // Same player again
        assert!(matches!(place(&mut game, 0, 7, 8), Err(GameError::NotYourTurn)));
    }

    #[test]
    fn double_pass_results_in_draw_and_single_pass_resets_on_place() {
        let mut game = GomokuGame::new();
        game.apply(0, GomokuAction::Pass).unwrap();
        assert_eq!(game.phase(), Phase::Playing);
        assert_eq!(game.current_turn(), Some(1));

        // White places -> resets consecutive passes
        place(&mut game, 1, 7, 7).unwrap();
        game.apply(0, GomokuAction::Pass).unwrap();
        assert_eq!(game.phase(), Phase::Playing);

        // White passes -> two consecutive passes -> draw
        game.apply(1, GomokuAction::Pass).unwrap();
        assert_eq!(game.phase(), Phase::Finished);
        let outcome = game.outcome().unwrap();
        assert!(outcome.is_draw);
        assert!(outcome.winners.is_empty());
        assert_eq!(outcome.reason, "double_pass");
    }

    #[test]
    fn full_board_without_five_results_in_draw() {
        let mut game = GomokuGame::new();
        // Construct a 15x15 pattern with no 5-in-a-row in any direction:
        // Group rows in pairs (0..1 -> base pattern A, 2..3 -> inverted, etc.)
        // Pattern per row r, col c: ((r / 2) + (c / 2)) % 2 gives 2x2 blocks?
        // Wait: 2x2 checkerboard has diagonals! Let's check:
        // For (r, c): let color = if (r % 2) == 0 { (c / 2) % 2 } else { ((c + 1) / 2) % 2 };
        // Wait: verify max run length in all 4 directions for:
        // Actually a known 5-free 2-coloring of 15x15 is:
        // Row r: shift by (r % 3) * 2 on repeating block [0, 0, 1, 1] -> let's verify!
        // Better yet, programmatically pick a guaranteed 5-free coloring for 15x15 with 113 black and 112 white!
        let mut blacks = Vec::new();
        let mut whites = Vec::new();
        for r in 0..BOARD_SIZE {
            let shift = match r % 4 {
                0 => 0,
                1 => 2,
                2 => 1,
                _ => 3,
            };
            for c in 0..BOARD_SIZE {
                let seat = if (c + shift) % 4 < 2 { 1 } else { 0 };
                if seat == 0 {
                    blacks.push((r, c));
                } else {
                    whites.push((r, c));
                }
            }
        }
        // Ensure blacks.len() == 113 and whites.len() == 112 (alternating turns)
        assert_eq!(blacks.len(), 113);
        assert_eq!(whites.len(), 112);

        for i in 0..112 {
            let (br, bc) = blacks[i];
            place(&mut game, 0, br, bc).unwrap();
            assert_eq!(game.phase(), Phase::Playing);
            let (wr, wc) = whites[i];
            place(&mut game, 1, wr, wc).unwrap();
            assert_eq!(game.phase(), Phase::Playing);
        }
        // 225th stone
        let (br, bc) = blacks[112];
        place(&mut game, 0, br, bc).unwrap();

        assert_eq!(game.phase(), Phase::Finished);
        let outcome = game.outcome().unwrap();
        assert!(outcome.is_draw);
        assert_eq!(outcome.reason, "board_full");
        assert_eq!(game.view(Viewer::Spectator).move_count, 225);
    }

    #[test]
    fn draw_offer_accept_and_decline() {
        let mut game = GomokuGame::new();
        // Cannot respond when no offer
        assert!(matches!(
            game.apply(1, GomokuAction::RespondDraw { accept: true }),
            Err(GameError::IllegalMove(_))
        ));

        // Seat 0 offers draw
        game.apply(0, GomokuAction::OfferDraw).unwrap();
        assert_eq!(game.view(Viewer::Spectator).draw_offer_from, Some(0));

        // Seat 0 cannot respond to own offer or offer again
        assert!(matches!(
            game.apply(0, GomokuAction::RespondDraw { accept: true }),
            Err(GameError::IllegalMove(_))
        ));
        assert!(matches!(
            game.apply(0, GomokuAction::OfferDraw),
            Err(GameError::IllegalMove(_))
        ));

        // Seat 1 declines
        game.apply(1, GomokuAction::RespondDraw { accept: false }).unwrap();
        assert_eq!(game.phase(), Phase::Playing);
        assert_eq!(game.view(Viewer::Spectator).draw_offer_from, None);

        // Seat 1 offers, seat 0 accepts
        game.apply(1, GomokuAction::OfferDraw).unwrap();
        game.apply(0, GomokuAction::RespondDraw { accept: true }).unwrap();
        assert_eq!(game.phase(), Phase::Finished);
        let outcome = game.outcome().unwrap();
        assert!(outcome.is_draw);
        assert_eq!(outcome.reason, "agreement");
    }

    #[test]
    fn resign_and_timeout_and_disconnect_timeout() {
        // Resign (even when not your turn)
        let mut g1 = GomokuGame::new();
        g1.apply(1, GomokuAction::Resign).unwrap();
        assert_eq!(g1.phase(), Phase::Finished);
        assert_eq!(g1.outcome().unwrap().winners, vec![0]);
        assert_eq!(g1.outcome().unwrap().reason, "resign");
        assert!(matches!(
            g1.apply(0, GomokuAction::Pass),
            Err(GameError::AlreadyFinished)
        ));

        // Timeout
        let mut g2 = GomokuGame::new();
        g2.on_timeout(0).unwrap();
        assert_eq!(g2.phase(), Phase::Finished);
        assert_eq!(g2.outcome().unwrap().winners, vec![1]);
        assert_eq!(g2.outcome().unwrap().reason, "timeout");

        // Disconnect timeout
        let mut g3 = GomokuGame::new();
        g3.on_disconnect_timeout(1).unwrap();
        assert_eq!(g3.phase(), Phase::Finished);
        assert_eq!(g3.outcome().unwrap().winners, vec![0]);
        assert_eq!(g3.outcome().unwrap().reason, "disconnect_timeout");
    }
}
