use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::games::{Game, GameError, GameEvent, GameOutcome, Phase, Seat, Viewer};

pub const ROWS: usize = 10;
pub const COLS: usize = 9;
pub const NATURAL_MOVE_LIMIT_PLIES: u32 = 100;
const MAX_DRAW_OFFERS_PER_SEAT: u8 = 10;

pub type Pos = (usize, usize);
pub type Board = [[Option<Piece>; COLS]; ROWS];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Red,
    Black,
}

impl Side {
    pub const fn seat(self) -> Seat {
        match self {
            Self::Red => 0,
            Self::Black => 1,
        }
    }

    pub const fn from_seat(seat: Seat) -> Option<Self> {
        match seat {
            0 => Some(Self::Red),
            1 => Some(Self::Black),
            _ => None,
        }
    }

    pub const fn opponent(self) -> Self {
        match self {
            Self::Red => Self::Black,
            Self::Black => Self::Red,
        }
    }

    const fn display_cn(self) -> &'static str {
        match self {
            Self::Red => "红方",
            Self::Black => "黑方",
        }
    }

    const fn has_crossed_river(self, row: usize) -> bool {
        match self {
            Self::Red => row <= 4,
            Self::Black => row >= 5,
        }
    }

    const fn in_own_half(self, row: usize) -> bool {
        match self {
            Self::Red => row >= 5,
            Self::Black => row <= 4,
        }
    }

    const fn in_palace(self, row: usize, col: usize) -> bool {
        let row_ok = match self {
            Self::Red => row >= 7 && row <= 9,
            Self::Black => row <= 2,
        };
        row_ok && col >= 3 && col <= 5
    }

    const fn forward_delta(self) -> isize {
        match self {
            Self::Red => -1,
            Self::Black => 1,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PieceKind {
    General,
    Advisor,
    Elephant,
    Horse,
    Chariot,
    Cannon,
    Soldier,
}

impl PieceKind {
    const fn is_attacking_material(self) -> bool {
        matches!(
            self,
            Self::Chariot | Self::Cannon | Self::Horse | Self::Soldier
        )
    }

    /// WXF 2018 material tier for equal-class exchange / chase comparison.
    /// Chariot (3) > Horse == Cannon (2) > Advisor == Elephant == Crossed Soldier (1) > Uncrossed Soldier (0).
    const fn wxf_tier(self, side: Side, row: usize) -> u8 {
        match self {
            Self::General => 4,
            Self::Chariot => 3,
            Self::Horse | Self::Cannon => 2,
            Self::Advisor | Self::Elephant => 1,
            Self::Soldier => {
                if side.has_crossed_river(row) {
                    1
                } else {
                    0
                }
            }
        }
    }

    /// Material value for WXF Static Exchange Evaluation (SEE).
    /// Horse and Cannon share equal value (450) per WXF equal-class rules.
    const fn see_value(self, side: Side, row: usize) -> i32 {
        match self {
            Self::General => 10_000,
            Self::Chariot => 900,
            Self::Horse | Self::Cannon => 450,
            Self::Advisor | Self::Elephant => 200,
            Self::Soldier => {
                if side.has_crossed_river(row) {
                    200
                } else {
                    100
                }
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Piece {
    pub side: Side,
    pub kind: PieceKind,
}

impl Piece {
    pub const fn new(side: Side, kind: PieceKind) -> Self {
        Self { side, kind }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct XiangqiMove {
    pub from: [usize; 2],
    pub to: [usize; 2],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct XiangqiLastMove {
    pub from: [usize; 2],
    pub to: [usize; 2],
    pub captured: Option<Piece>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum XiangqiAction {
    Move { from: [usize; 2], to: [usize; 2] },
    Resign,
    OfferDraw,
    RespondDraw { accept: bool },
}

#[derive(Debug, Clone, Serialize)]
pub struct XiangqiView {
    pub board: Board,
    pub current_turn: Option<Seat>,
    pub in_check: Option<Side>,
    pub last_move: Option<XiangqiLastMove>,
    pub legal_moves: Vec<XiangqiMove>,
    pub halfmove_clock: u32,
    pub move_count: u32,
    pub draw_offer_from: Option<Seat>,
    pub wxf_notice: Option<String>,
    pub phase: Phase,
    pub outcome: Option<GameOutcome>,
}

#[derive(Debug, Clone)]
struct HistoryEntry {
    hash: u64,
    board: Board,
    side_to_move: Side,
    /// Side that made the move leading into this position (None for initial position at index 0).
    last_mover: Option<Side>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MoveClass {
    Check,
    MateThreat,
    Chase,
    Idle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CycleVerdict {
    PerpetualCheck,
    PerpetualChase,
    Allowed,
}

enum WxfDecision {
    Loss {
        loser: Side,
        reason: &'static str,
        description: String,
    },
    Draw {
        description: &'static str,
    },
}

#[derive(Debug, Clone)]
pub struct XiangqiGame {
    board: Board,
    current_turn: Side,
    last_move: Option<XiangqiLastMove>,
    halfmove_clock: u32,
    move_count: u32,
    draw_offer_from: Option<Seat>,
    draw_offers_made: [u8; 2],
    wxf_notice: Option<String>,
    phase: Phase,
    outcome: Option<GameOutcome>,
    history: Vec<HistoryEntry>,
}

impl Default for XiangqiGame {
    fn default() -> Self {
        Self::new()
    }
}

impl XiangqiGame {
    pub fn new() -> Self {
        Self::from_position(initial_board(), Side::Red)
    }

    pub fn from_position(board: Board, current_turn: Side) -> Self {
        let hash = hash_position(&board, current_turn);
        Self {
            board,
            current_turn,
            last_move: None,
            halfmove_clock: 0,
            move_count: 0,
            draw_offer_from: None,
            draw_offers_made: [0; 2],
            wxf_notice: None,
            phase: Phase::Playing,
            outcome: None,
            history: vec![HistoryEntry {
                hash,
                board,
                side_to_move: current_turn,
                last_mover: None,
            }],
        }
    }

    fn ensure_playing(&self) -> Result<(), GameError> {
        match self.phase {
            Phase::Playing => Ok(()),
            Phase::Finished => Err(GameError::AlreadyFinished),
            Phase::Setup => Err(GameError::InvalidPhase("game is in setup phase".into())),
        }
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

    fn finish_timeout(
        &mut self,
        seat: Seat,
        event_kind: &str,
        reason: &str,
    ) -> Result<Vec<GameEvent>, GameError> {
        let side = Side::from_seat(seat).ok_or(GameError::InvalidSeat(seat))?;
        self.ensure_playing()?;

        let winner = side.opponent().seat();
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

    /// Evaluates WXF 2018 repetition rules (Articles 19–20) after pushing the latest position.
    fn evaluate_wxf_repetition(&mut self, events: &mut Vec<GameEvent>) {
        let curr_idx = self.history.len() - 1;
        let curr = &self.history[curr_idx];

        let mut occurrences = Vec::new();
        for (idx, entry) in self.history.iter().enumerate() {
            if entry.hash == curr.hash
                && entry.side_to_move == curr.side_to_move
                && entry.board == curr.board
            {
                occurrences.push(idx);
            }
        }

        if occurrences.len() < 3 {
            self.wxf_notice = None;
            return;
        }

        let cycle_start = occurrences[occurrences.len() - 2];
        let decision = adjudicate_cycle(&self.history, cycle_start, curr_idx);

        if occurrences.len() == 3 {
            let notice = match &decision {
                WxfDecision::Loss { description, .. } => {
                    format!("WXF 2018 第3次重复警告：{description}")
                }
                WxfDecision::Draw { description } => {
                    format!("WXF 2018 第3次重复提醒：{description}（第4次循环判和）")
                }
            };
            self.wxf_notice = Some(notice.clone());
            events.push(GameEvent {
                kind: "wxf_warning".into(),
                payload: json!({
                    "occurrence": 3,
                    "notice": notice,
                }),
            });
            return;
        }

        // 4th occurrence (completed repeating cycle after pending warning) -> adjudicate.
        match decision {
            WxfDecision::Loss {
                loser,
                reason,
                description,
            } => {
                let winner = loser.opponent().seat();
                self.wxf_notice = Some(format!("WXF 2018 裁定：{description}"));
                self.finish_with(
                    GameOutcome {
                        winners: vec![winner],
                        is_draw: false,
                        voided: false,
                        reason: reason.into(),
                        scores: None,
                    },
                    events,
                );
            }
            WxfDecision::Draw { description } => {
                self.wxf_notice = Some(format!("WXF 2018 裁定：{description}"));
                self.finish_with(
                    GameOutcome {
                        winners: vec![],
                        is_draw: true,
                        voided: false,
                        reason: "wxf_repetition_draw".into(),
                        scores: None,
                    },
                    events,
                );
            }
        }
    }
}

impl Game for XiangqiGame {
    type Action = XiangqiAction;
    type View = XiangqiView;

    fn apply(&mut self, seat: Seat, action: Self::Action) -> Result<Vec<GameEvent>, GameError> {
        let side = Side::from_seat(seat).ok_or(GameError::InvalidSeat(seat))?;
        self.ensure_playing()?;

        match action {
            XiangqiAction::Move { from, to } => {
                if side != self.current_turn {
                    return Err(GameError::NotYourTurn);
                }
                let from_pos = (from[0], from[1]);
                let to_pos = (to[0], to[1]);
                if from_pos.0 >= ROWS || from_pos.1 >= COLS || to_pos.0 >= ROWS || to_pos.1 >= COLS
                {
                    return Err(GameError::IllegalMove("coordinates out of bounds".into()));
                }
                let piece = self.board[from_pos.0][from_pos.1]
                    .ok_or_else(|| GameError::IllegalMove("no piece at source square".into()))?;
                if piece.side != side {
                    return Err(GameError::IllegalMove("piece does not belong to you".into()));
                }
                if !is_legal_move(&self.board, side, from_pos, to_pos) {
                    return Err(GameError::IllegalMove(format!(
                        "illegal move from {:?} to {:?}",
                        from, to
                    )));
                }

                let captured = self.board[to_pos.0][to_pos.1];
                self.board[to_pos.0][to_pos.1] = Some(piece);
                self.board[from_pos.0][from_pos.1] = None;

                self.last_move = Some(XiangqiLastMove { from, to, captured });
                self.move_count += 1;
                if captured.is_some() {
                    self.halfmove_clock = 0;
                } else {
                    self.halfmove_clock += 1;
                }
                self.draw_offer_from = None;

                let next_side = side.opponent();
                self.current_turn = next_side;
                let next_in_check = is_in_check(&self.board, next_side);

                let hash = hash_position(&self.board, next_side);
                self.history.push(HistoryEntry {
                    hash,
                    board: self.board,
                    side_to_move: next_side,
                    last_mover: Some(side),
                });

                let mut events = vec![GameEvent {
                    kind: "move".into(),
                    payload: json!({
                        "seat": seat,
                        "from": from,
                        "to": to,
                        "piece": piece,
                        "captured": captured,
                        "in_check": next_in_check.then_some(next_side),
                    }),
                }];

                // 1. Checkmate or Stalemate (困毙 — in Xiangqi stalemate is a LOSS for the stalemated player)
                if !has_any_legal_move(&self.board, next_side) {
                    let reason = if next_in_check {
                        "checkmate"
                    } else {
                        "stalemate"
                    };
                    self.finish_with(
                        GameOutcome {
                            winners: vec![seat],
                            is_draw: false,
                            voided: false,
                            reason: reason.into(),
                            scores: None,
                        },
                        &mut events,
                    );
                    return Ok(events);
                }

                // 2. Insufficient material (only Generals / Advisors / Elephants left on both sides)
                if is_insufficient_material(&self.board) {
                    self.finish_with(
                        GameOutcome {
                            winners: vec![],
                            is_draw: true,
                            voided: false,
                            reason: "insufficient_material".into(),
                            scores: None,
                        },
                        &mut events,
                    );
                    return Ok(events);
                }

                // 3. WXF 2018 repetition & chess-rule adjudication (Articles 19–20)
                self.evaluate_wxf_repetition(&mut events);
                if self.phase == Phase::Finished {
                    return Ok(events);
                }

                // 4. WXF 2018 natural move limit: 50 full rounds / 100 half-moves without capture
                if self.halfmove_clock >= NATURAL_MOVE_LIMIT_PLIES {
                    self.finish_with(
                        GameOutcome {
                            winners: vec![],
                            is_draw: true,
                            voided: false,
                            reason: "natural_move_limit".into(),
                            scores: None,
                        },
                        &mut events,
                    );
                }

                Ok(events)
            }

            XiangqiAction::Resign => {
                let winner = side.opponent().seat();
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

            XiangqiAction::OfferDraw => {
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

            XiangqiAction::RespondDraw { accept } => {
                match self.draw_offer_from {
                    None => return Err(GameError::IllegalMove("no pending draw offer".into())),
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

    fn view(&self, viewer: Viewer) -> Self::View {
        let in_check = if is_in_check(&self.board, self.current_turn) {
            Some(self.current_turn)
        } else {
            None
        };

        let legal_moves = match (self.phase, viewer) {
            (Phase::Playing, Viewer::Player { seat }) if seat == self.current_turn.seat() => {
                generate_legal_moves(&self.board, self.current_turn)
            }
            _ => Vec::new(),
        };

        XiangqiView {
            board: self.board,
            current_turn: self.current_turn(),
            in_check,
            last_move: self.last_move,
            legal_moves,
            halfmove_clock: self.halfmove_clock,
            move_count: self.move_count,
            draw_offer_from: self.draw_offer_from,
            wxf_notice: self.wxf_notice.clone(),
            phase: self.phase,
            outcome: self.outcome.clone(),
        }
    }

    fn phase(&self) -> Phase {
        self.phase
    }

    fn current_turn(&self) -> Option<Seat> {
        if self.phase == Phase::Playing {
            Some(self.current_turn.seat())
        } else {
            None
        }
    }

    fn outcome(&self) -> Option<GameOutcome> {
        self.outcome.clone()
    }
}

pub fn initial_board() -> Board {
    let mut b: Board = [[None; COLS]; ROWS];

    let back_rank = [
        PieceKind::Chariot,
        PieceKind::Horse,
        PieceKind::Elephant,
        PieceKind::Advisor,
        PieceKind::General,
        PieceKind::Advisor,
        PieceKind::Elephant,
        PieceKind::Horse,
        PieceKind::Chariot,
    ];

    for (col, &kind) in back_rank.iter().enumerate() {
        b[0][col] = Some(Piece::new(Side::Black, kind));
        b[9][col] = Some(Piece::new(Side::Red, kind));
    }

    b[2][1] = Some(Piece::new(Side::Black, PieceKind::Cannon));
    b[2][7] = Some(Piece::new(Side::Black, PieceKind::Cannon));
    b[7][1] = Some(Piece::new(Side::Red, PieceKind::Cannon));
    b[7][7] = Some(Piece::new(Side::Red, PieceKind::Cannon));

    for col in (0..COLS).step_by(2) {
        b[3][col] = Some(Piece::new(Side::Black, PieceKind::Soldier));
        b[6][col] = Some(Piece::new(Side::Red, PieceKind::Soldier));
    }

    b
}

fn in_bounds(r: isize, c: isize) -> bool {
    (0..ROWS as isize).contains(&r) && (0..COLS as isize).contains(&c)
}

fn find_general(board: &Board, side: Side) -> Option<Pos> {
    let row_range = match side {
        Side::Black => 0..=2,
        Side::Red => 7..=9,
    };
    let target = Some(Piece::new(side, PieceKind::General));
    for r in row_range {
        for (offset, &cell) in board[r][3..=5].iter().enumerate() {
            if cell == target {
                return Some((r, 3 + offset));
            }
        }
    }
    None
}

fn generals_facing(board: &Board) -> bool {
    let (Some((br, bc)), Some((rr, rc))) = (
        find_general(board, Side::Black),
        find_general(board, Side::Red),
    ) else {
        return false;
    };
    if bc != rc {
        return false;
    }
    board[(br + 1)..rr].iter().all(|row| row[bc].is_none())
}

/// Checks whether `target` can be captured by any piece of `attacker_side` (pseudo-legally).
fn is_square_attacked_by(board: &Board, target: Pos, attacker_side: Side) -> bool {
    let (tr, tc) = target;

    // 1. Orthogonal rays: Chariot, Cannon, and adjacent General
    const ORTHO: [(isize, isize); 4] = [(-1, 0), (1, 0), (0, -1), (0, 1)];
    for (dr, dc) in ORTHO {
        let mut r = tr as isize + dr;
        let mut c = tc as isize + dc;
        let mut seen_screen = false;
        let mut dist = 1usize;

        while in_bounds(r, c) {
            if let Some(p) = board[r as usize][c as usize] {
                if !seen_screen {
                    if p.side == attacker_side {
                        match p.kind {
                            PieceKind::Chariot => return true,
                            PieceKind::General
                                if dist == 1 && attacker_side.in_palace(tr, tc) =>
                            {
                                return true;
                            }
                            _ => {}
                        }
                    }
                    seen_screen = true;
                } else {
                    if p.side == attacker_side && p.kind == PieceKind::Cannon {
                        return true;
                    }
                    break;
                }
            }
            r += dr;
            c += dc;
            dist += 1;
        }
    }

    // 2. Horse attacks (checking the horse's own leg square!)
    const HORSE_OFFSETS: [(isize, isize); 8] = [
        (-2, -1),
        (-2, 1),
        (2, -1),
        (2, 1),
        (-1, -2),
        (1, -2),
        (-1, 2),
        (1, 2),
    ];
    for (dr, dc) in HORSE_OFFSETS {
        let hr = tr as isize + dr;
        let hc = tc as isize + dc;
        if !in_bounds(hr, hc) {
            continue;
        }
        if board[hr as usize][hc as usize] == Some(Piece::new(attacker_side, PieceKind::Horse)) {
            // Direction from horse (hr, hc) to target (tr, tc) is (-dr, -dc);
            // integer division by 2 yields the exact orthogonal leg step from the horse.
            let leg_r = (hr + (-dr) / 2) as usize;
            let leg_c = (hc + (-dc) / 2) as usize;
            if board[leg_r][leg_c].is_none() {
                return true;
            }
        }
    }

    // 3. Soldier attacks
    let back_r = tr as isize - attacker_side.forward_delta();
    if in_bounds(back_r, tc as isize)
        && board[back_r as usize][tc] == Some(Piece::new(attacker_side, PieceKind::Soldier))
    {
        return true;
    }
    if attacker_side.has_crossed_river(tr) {
        for dc in [-1isize, 1] {
            let sc = tc as isize + dc;
            if in_bounds(tr as isize, sc)
                && board[tr][sc as usize] == Some(Piece::new(attacker_side, PieceKind::Soldier))
            {
                return true;
            }
        }
    }

    // 4. Advisor attacks (only possible if target is inside attacker's palace)
    if attacker_side.in_palace(tr, tc) {
        for (dr, dc) in [(-1isize, -1isize), (-1, 1), (1, -1), (1, 1)] {
            let ar = tr as isize + dr;
            let ac = tc as isize + dc;
            if in_bounds(ar, ac)
                && attacker_side.in_palace(ar as usize, ac as usize)
                && board[ar as usize][ac as usize]
                    == Some(Piece::new(attacker_side, PieceKind::Advisor))
            {
                return true;
            }
        }
    }

    // 5. Elephant attacks (only possible if target is in attacker's half)
    if attacker_side.in_own_half(tr) {
        for (dr, dc) in [(-2isize, -2isize), (-2, 2), (2, -2), (2, 2)] {
            let er = tr as isize + dr;
            let ec = tc as isize + dc;
            if in_bounds(er, ec)
                && attacker_side.in_own_half(er as usize)
                && board[er as usize][ec as usize]
                    == Some(Piece::new(attacker_side, PieceKind::Elephant))
            {
                let eye_r = (tr as isize + dr / 2) as usize;
                let eye_c = (tc as isize + dc / 2) as usize;
                if board[eye_r][eye_c].is_none() {
                    return true;
                }
            }
        }
    }

    false
}

pub fn is_in_check(board: &Board, side: Side) -> bool {
    if generals_facing(board) {
        return true;
    }
    let Some(general_pos) = find_general(board, side) else {
        return true;
    };
    is_square_attacked_by(board, general_pos, side.opponent())
}

fn pseudo_moves_from(board: &Board, from: Pos, piece: Piece, out: &mut Vec<Pos>) {
    let (r, c) = from;
    let side = piece.side;

    match piece.kind {
        PieceKind::General => {
            for (dr, dc) in [(-1isize, 0), (1, 0), (0, -1), (0, 1)] {
                let nr = r as isize + dr;
                let nc = c as isize + dc;
                if in_bounds(nr, nc) {
                    let (ur, uc) = (nr as usize, nc as usize);
                    if side.in_palace(ur, uc) && board[ur][uc].is_none_or(|p| p.side != side) {
                        out.push((ur, uc));
                    }
                }
            }
        }
        PieceKind::Advisor => {
            for (dr, dc) in [(-1isize, -1), (-1, 1), (1, -1), (1, 1)] {
                let nr = r as isize + dr;
                let nc = c as isize + dc;
                if in_bounds(nr, nc) {
                    let (ur, uc) = (nr as usize, nc as usize);
                    if side.in_palace(ur, uc) && board[ur][uc].is_none_or(|p| p.side != side) {
                        out.push((ur, uc));
                    }
                }
            }
        }
        PieceKind::Elephant => {
            for (dr, dc) in [(-2isize, -2), (-2, 2), (2, -2), (2, 2)] {
                let nr = r as isize + dr;
                let nc = c as isize + dc;
                if in_bounds(nr, nc) {
                    let (ur, uc) = (nr as usize, nc as usize);
                    let eye_r = (r as isize + dr / 2) as usize;
                    let eye_c = (c as isize + dc / 2) as usize;
                    if side.in_own_half(ur)
                        && board[eye_r][eye_c].is_none()
                        && board[ur][uc].is_none_or(|p| p.side != side)
                    {
                        out.push((ur, uc));
                    }
                }
            }
        }
        PieceKind::Horse => {
            struct HorseStep {
                leg: (isize, isize),
                targets: [(isize, isize); 2],
            }
            const STEPS: [HorseStep; 4] = [
                HorseStep { leg: (-1, 0), targets: [(-2, -1), (-2, 1)] },
                HorseStep { leg: (1, 0), targets: [(2, -1), (2, 1)] },
                HorseStep { leg: (0, -1), targets: [(-1, -2), (1, -2)] },
                HorseStep { leg: (0, 1), targets: [(-1, 2), (1, 2)] },
            ];
            for step in STEPS {
                let (ldr, ldc) = step.leg;
                let lr = r as isize + ldr;
                let lc = c as isize + ldc;
                if !in_bounds(lr, lc) || board[lr as usize][lc as usize].is_some() {
                    continue;
                }
                for (dr, dc) in step.targets {
                    let nr = r as isize + dr;
                    let nc = c as isize + dc;
                    if in_bounds(nr, nc) {
                        let (ur, uc) = (nr as usize, nc as usize);
                        if board[ur][uc].is_none_or(|p| p.side != side) {
                            out.push((ur, uc));
                        }
                    }
                }
            }
        }
        PieceKind::Chariot => {
            for (dr, dc) in [(-1isize, 0), (1, 0), (0, -1), (0, 1)] {
                let mut nr = r as isize + dr;
                let mut nc = c as isize + dc;
                while in_bounds(nr, nc) {
                    let (ur, uc) = (nr as usize, nc as usize);
                    match board[ur][uc] {
                        None => out.push((ur, uc)),
                        Some(p) => {
                            if p.side != side {
                                out.push((ur, uc));
                            }
                            break;
                        }
                    }
                    nr += dr;
                    nc += dc;
                }
            }
        }
        PieceKind::Cannon => {
            for (dr, dc) in [(-1isize, 0), (1, 0), (0, -1), (0, 1)] {
                let mut nr = r as isize + dr;
                let mut nc = c as isize + dc;
                let mut jumped = false;
                while in_bounds(nr, nc) {
                    let (ur, uc) = (nr as usize, nc as usize);
                    match board[ur][uc] {
                        None => {
                            if !jumped {
                                out.push((ur, uc));
                            }
                        }
                        Some(p) => {
                            if !jumped {
                                jumped = true;
                            } else {
                                if p.side != side {
                                    out.push((ur, uc));
                                }
                                break;
                            }
                        }
                    }
                    nr += dr;
                    nc += dc;
                }
            }
        }
        PieceKind::Soldier => {
            let fr = r as isize + side.forward_delta();
            if in_bounds(fr, c as isize) {
                let ur = fr as usize;
                if board[ur][c].is_none_or(|p| p.side != side) {
                    out.push((ur, c));
                }
            }
            if side.has_crossed_river(r) {
                for dc in [-1isize, 1] {
                    let nc = c as isize + dc;
                    if in_bounds(r as isize, nc) {
                        let uc = nc as usize;
                        if board[r][uc].is_none_or(|p| p.side != side) {
                            out.push((r, uc));
                        }
                    }
                }
            }
        }
    }
}

fn apply_move_copy(board: &Board, from: Pos, to: Pos) -> Board {
    let mut next = *board;
    next[to.0][to.1] = next[from.0][from.1];
    next[from.0][from.1] = None;
    next
}

pub fn is_legal_move(board: &Board, side: Side, from: Pos, to: Pos) -> bool {
    let Some(piece) = board[from.0][from.1] else {
        return false;
    };
    if piece.side != side {
        return false;
    }
    let mut targets = Vec::with_capacity(18);
    pseudo_moves_from(board, from, piece, &mut targets);
    if !targets.contains(&to) {
        return false;
    }
    let next = apply_move_copy(board, from, to);
    !is_in_check(&next, side)
}

pub fn generate_legal_moves(board: &Board, side: Side) -> Vec<XiangqiMove> {
    let mut moves = Vec::new();
    let mut targets = Vec::with_capacity(18);

    for r in 0..ROWS {
        for c in 0..COLS {
            let Some(piece) = board[r][c] else { continue };
            if piece.side != side {
                continue;
            }
            targets.clear();
            pseudo_moves_from(board, (r, c), piece, &mut targets);
            for &to in &targets {
                let next = apply_move_copy(board, (r, c), to);
                if !is_in_check(&next, side) {
                    moves.push(XiangqiMove {
                        from: [r, c],
                        to: [to.0, to.1],
                    });
                }
            }
        }
    }
    moves
}

fn has_any_legal_move(board: &Board, side: Side) -> bool {
    let mut targets = Vec::with_capacity(18);
    for r in 0..ROWS {
        for c in 0..COLS {
            let Some(piece) = board[r][c] else { continue };
            if piece.side != side {
                continue;
            }
            targets.clear();
            pseudo_moves_from(board, (r, c), piece, &mut targets);
            for &to in &targets {
                let next = apply_move_copy(board, (r, c), to);
                if !is_in_check(&next, side) {
                    return true;
                }
            }
        }
    }
    false
}

fn is_insufficient_material(board: &Board) -> bool {
    for row in board {
        for cell in row {
            if let Some(piece) = cell
                && piece.kind.is_attacking_material()
            {
                return false;
            }
        }
    }
    true
}

fn hash_position(board: &Board, side_to_move: Side) -> u64 {
    // Deterministic 64-bit FNV-1a over the 90 board cells + side to move.
    let mut h: u64 = 0xcbf29ce484222325;
    let prime: u64 = 0x100000001b3;

    for row in board {
        for cell in row {
            let byte: u8 = match cell {
                None => 0,
                Some(p) => {
                    let s = match p.side {
                        Side::Red => 0,
                        Side::Black => 1,
                    };
                    let k = match p.kind {
                        PieceKind::General => 1,
                        PieceKind::Advisor => 2,
                        PieceKind::Elephant => 3,
                        PieceKind::Horse => 4,
                        PieceKind::Chariot => 5,
                        PieceKind::Cannon => 6,
                        PieceKind::Soldier => 7,
                    };
                    1 + s * 7 + k
                }
            };
            h ^= u64::from(byte);
            h = h.wrapping_mul(prime);
        }
    }

    h ^= match side_to_move {
        Side::Red => 0x55,
        Side::Black => 0xaa,
    };
    h.wrapping_mul(prime)
}

// ============================================================================
// WXF 2018 Articles 19–20: Move Classification, True/False Root & Adjudication
// ============================================================================

/// Returns all `(from, piece)` of `attacker_side` that can legally capture `target_sq`.
fn legal_attackers_of_square(
    board: &Board,
    attacker_side: Side,
    target_sq: Pos,
) -> Vec<(Pos, Piece)> {
    let mut res = Vec::new();
    let mut targets = Vec::with_capacity(18);

    for r in 0..ROWS {
        for c in 0..COLS {
            let Some(piece) = board[r][c] else { continue };
            if piece.side != attacker_side {
                continue;
            }
            targets.clear();
            pseudo_moves_from(board, (r, c), piece, &mut targets);
            if targets.contains(&target_sq) {
                let next = apply_move_copy(board, (r, c), target_sq);
                if !is_in_check(&next, attacker_side) {
                    res.push(((r, c), piece));
                }
            }
        }
    }
    res
}

/// Checks if `attacker` has a legal immediate checkmate (or stalemate-win) in 1 move if `defender` passes.
fn has_mate_in_one(board: &Board, attacker: Side) -> bool {
    let defender = attacker.opponent();
    let mut targets = Vec::with_capacity(18);

    for r in 0..ROWS {
        for c in 0..COLS {
            let Some(piece) = board[r][c] else { continue };
            if piece.side != attacker {
                continue;
            }
            targets.clear();
            pseudo_moves_from(board, (r, c), piece, &mut targets);
            for &to in &targets {
                let next = apply_move_copy(board, (r, c), to);
                if is_in_check(&next, attacker) {
                    continue;
                }
                // In Xiangqi, delivering either checkmate or stalemate (困毙) is an immediate win.
                if !has_any_legal_move(&next, defender) {
                    return true;
                }
            }
        }
    }
    false
}

/// Static Exchange Evaluation (SEE) on `target_sq` after `capturer_side` has already captured on `target_sq`.
/// Distinguishes WXF True Root (真根) from False Root (假根):
/// - Pinned / illegal recapturers are excluded by `legal_attackers_of_square`.
/// - Depth-0 recapturers that allow an immediate checkmate-in-1 (杀着假根) are excluded.
fn see_after_capture(
    board_after_cap: &Board,
    captured_value: i32,
    capturer_side: Side,
    capturer_value: i32,
    target_sq: Pos,
    depth: u8,
) -> i32 {
    if depth >= 6 {
        return captured_value;
    }
    let defender = capturer_side.opponent();
    let mut best_defender_gain = 0;

    for (recap_from, recap_piece) in legal_attackers_of_square(board_after_cap, defender, target_sq)
    {
        let next = apply_move_copy(board_after_cap, recap_from, target_sq);
        if depth == 0 && has_mate_in_one(&next, capturer_side) {
            continue;
        }
        let recap_val = recap_piece.kind.see_value(defender, target_sq.0);
        let defender_gain = see_after_capture(
            &next,
            capturer_value,
            defender,
            recap_val,
            target_sq,
            depth + 1,
        );
        if defender_gain > best_defender_gain {
            best_defender_gain = defender_gain;
        }
    }

    captured_value - best_defender_gain
}

fn see_capture(board: &Board, attacker_side: Side, from: Pos, target_sq: Pos) -> Option<i32> {
    let attacker = board[from.0][from.1]?;
    let victim = board[target_sq.0][target_sq.1]?;
    if attacker.side != attacker_side || victim.side == attacker_side {
        return None;
    }
    let next = apply_move_copy(board, from, target_sq);
    if is_in_check(&next, attacker_side) {
        return None;
    }
    let victim_val = victim.kind.see_value(victim.side, target_sq.0);
    let attacker_val = attacker.kind.see_value(attacker_side, target_sq.0);
    Some(see_after_capture(
        &next,
        victim_val,
        attacker_side,
        attacker_val,
        target_sq,
        0,
    ))
}

/// Computes the set of enemy piece positions `target_sq` that are validly chased by `mover` under WXF 2018.
fn valid_chase_targets(board: &Board, mover: Side) -> Vec<Pos> {
    let opponent = mover.opponent();
    let mut chased = Vec::new();

    for tr in 0..ROWS {
        for tc in 0..COLS {
            let Some(target) = board[tr][tc] else {
                continue;
            };
            if target.side != opponent {
                continue;
            }
            // WXF target exceptions: General (handled by Check) and uncrossed Soldiers cannot be illegally chased.
            if target.kind == PieceKind::General {
                continue;
            }
            if target.kind == PieceKind::Soldier && !opponent.has_crossed_river(tr) {
                continue;
            }

            let target_pos = (tr, tc);
            let target_tier = target.kind.wxf_tier(opponent, tr);
            let attackers = legal_attackers_of_square(board, mover, target_pos);

            let mut target_is_chased = false;
            for (att_pos, attacker) in attackers {
                // WXF attacker exception: General and Soldier never commit illegal Chase (将帅/兵卒长捉作和).
                if matches!(attacker.kind, PieceKind::General | PieceKind::Soldier) {
                    continue;
                }

                let attacker_tier = attacker.kind.wxf_tier(mover, att_pos.0);

                // WXF Mutual Exchange (兑 / 同类子互吃): equal-tier pieces mutually attacking each other.
                if attacker_tier == target_tier
                    && is_legal_move(board, opponent, target_pos, att_pos)
                {
                    let after_counter = apply_move_copy(board, target_pos, att_pos);
                    if !has_mate_in_one(&after_counter, mover) {
                        continue;
                    }
                }

                // WXF Sacrifice (献): if opponent can legally capture the attacking piece itself for net gain,
                // mover is offering/sacrificing the attacker rather than executing a forcing chase.
                let attacker_is_sacrificed = legal_attackers_of_square(board, opponent, att_pos)
                    .into_iter()
                    .any(|(opp_from, _)| {
                        let after_cap = apply_move_copy(board, opp_from, att_pos);
                        if has_mate_in_one(&after_cap, mover) {
                            return false;
                        }
                        see_capture(board, opponent, opp_from, att_pos).is_some_and(|gain| gain > 0)
                    });
                if attacker_is_sacrificed {
                    continue;
                }

                // Check True Root vs False Root and value difference via SEE.
                if let Some(net_gain) = see_capture(board, mover, att_pos, target_pos)
                    && net_gain > 0
                {
                    target_is_chased = true;
                    break;
                }
            }

            if target_is_chased {
                chased.push(target_pos);
            }
        }
    }

    chased
}

fn classify_move(board_before: &Board, board_after: &Board, mover: Side) -> MoveClass {
    let opponent = mover.opponent();

    // 1. Check (将)
    if is_in_check(board_after, opponent) {
        return MoveClass::Check;
    }

    // 2. MateThreat (杀): immediate mate-in-1 if opponent passes
    if has_mate_in_one(board_after, mover) {
        return MoveClass::MateThreat;
    }

    // 3. Chase (捉): newly created valid chase against an enemy piece
    let before_targets = valid_chase_targets(board_before, mover);
    let after_targets = valid_chase_targets(board_after, mover);
    if after_targets.iter().any(|sq| !before_targets.contains(sq)) {
        return MoveClass::Chase;
    }

    // 4. Idle (闲 — includes 兑/献/拦/帅兵捉子/有真根子/闲着)
    MoveClass::Idle
}

fn classify_cycle(classes: &[MoveClass]) -> CycleVerdict {
    if classes.is_empty() {
        return CycleVerdict::Allowed;
    }
    if classes.iter().all(|&c| c == MoveClass::Check) {
        CycleVerdict::PerpetualCheck
    } else if classes.iter().all(|&c| c == MoveClass::Chase) {
        CycleVerdict::PerpetualChase
    } else {
        // Under WXF 2018 Articles 19–20:
        // Perpetual mate threat (长杀), one-check-one-mate (一将一杀), one-check-one-chase (一将一捉),
        // one-check-one-idle (一将一闲), one-chase-one-idle (一捉一闲), and all-idle are ALLOWED.
        CycleVerdict::Allowed
    }
}

fn adjudicate_cycle(
    history: &[HistoryEntry],
    cycle_start: usize,
    cycle_end: usize,
) -> WxfDecision {
    let mut red_classes = Vec::new();
    let mut black_classes = Vec::new();

    for idx in (cycle_start + 1)..=cycle_end {
        if let Some(mover) = history[idx].last_mover {
            let cls = classify_move(&history[idx - 1].board, &history[idx].board, mover);
            match mover {
                Side::Red => red_classes.push(cls),
                Side::Black => black_classes.push(cls),
            }
        }
    }

    let red_v = classify_cycle(&red_classes);
    let black_v = classify_cycle(&black_classes);

    match (red_v, black_v) {
        (CycleVerdict::PerpetualCheck, CycleVerdict::PerpetualCheck) => WxfDecision::Draw {
            description: "双方长将，不变作和",
        },
        (CycleVerdict::PerpetualChase, CycleVerdict::PerpetualChase) => WxfDecision::Draw {
            description: "双方长捉，不变作和",
        },
        (CycleVerdict::PerpetualCheck, CycleVerdict::PerpetualChase) => WxfDecision::Loss {
            loser: Side::Red,
            reason: "wxf_perpetual_check",
            description: format!("{}长将对{}长捉，{}变着，不变判负", Side::Red.display_cn(), Side::Black.display_cn(), Side::Red.display_cn()),
        },
        (CycleVerdict::PerpetualChase, CycleVerdict::PerpetualCheck) => WxfDecision::Loss {
            loser: Side::Black,
            reason: "wxf_perpetual_check",
            description: format!("{}长将对{}长捉，{}变着，不变判负", Side::Black.display_cn(), Side::Red.display_cn(), Side::Black.display_cn()),
        },
        (CycleVerdict::PerpetualCheck, CycleVerdict::Allowed) => WxfDecision::Loss {
            loser: Side::Red,
            reason: "wxf_perpetual_check",
            description: format!("{}长将，{}必须变着，否则判负", Side::Red.display_cn(), Side::Red.display_cn()),
        },
        (CycleVerdict::Allowed, CycleVerdict::PerpetualCheck) => WxfDecision::Loss {
            loser: Side::Black,
            reason: "wxf_perpetual_check",
            description: format!("{}长将，{}必须变着，否则判负", Side::Black.display_cn(), Side::Black.display_cn()),
        },
        (CycleVerdict::PerpetualChase, CycleVerdict::Allowed) => WxfDecision::Loss {
            loser: Side::Red,
            reason: "wxf_perpetual_chase",
            description: format!("{}长捉，{}必须变着，否则判负", Side::Red.display_cn(), Side::Red.display_cn()),
        },
        (CycleVerdict::Allowed, CycleVerdict::PerpetualChase) => WxfDecision::Loss {
            loser: Side::Black,
            reason: "wxf_perpetual_chase",
            description: format!("{}长捉，{}必须变着，否则判负", Side::Black.display_cn(), Side::Black.display_cn()),
        },
        (CycleVerdict::Allowed, CycleVerdict::Allowed) => WxfDecision::Draw {
            description: "双方均为允许着法，不变作和",
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn empty_board() -> Board {
        [[None; COLS]; ROWS]
    }

    fn put(b: &mut Board, r: usize, c: usize, side: Side, kind: PieceKind) {
        b[r][c] = Some(Piece::new(side, kind));
    }

    fn mv(
        game: &mut XiangqiGame,
        seat: Seat,
        from: [usize; 2],
        to: [usize; 2],
    ) -> Result<Vec<GameEvent>, GameError> {
        game.apply(seat, XiangqiAction::Move { from, to })
    }

    // ------------------------------------------------------------------------
    // Basic Setup, View Contract, Actions
    // ------------------------------------------------------------------------

    #[test]
    fn initial_setup_and_view_contract() {
        let game = XiangqiGame::new();
        assert_eq!(game.phase(), Phase::Playing);
        assert_eq!(game.current_turn(), Some(0));

        // Red (current turn) gets legal_moves; Black & Spectator get empty legal_moves
        let red_view = game.view(Viewer::Player { seat: 0 });
        let black_view = game.view(Viewer::Player { seat: 1 });
        let spec_view = game.view(Viewer::Spectator);

        assert_eq!(red_view.legal_moves.len(), 44); // Standard Xiangqi opening has exactly 44 legal moves!
        assert!(black_view.legal_moves.is_empty());
        assert!(spec_view.legal_moves.is_empty());

        let v = serde_json::to_value(&red_view).unwrap();
        assert_eq!(v["board"].as_array().unwrap().len(), 10);
        assert_eq!(v["board"][0].as_array().unwrap().len(), 9);
        assert_eq!(v["board"][0][0]["side"], "black");
        assert_eq!(v["board"][0][0]["kind"], "chariot");
        assert_eq!(v["board"][9][4]["side"], "red");
        assert_eq!(v["board"][9][4]["kind"], "general");
        assert_eq!(v["current_turn"], 0);
        assert!(v["in_check"].is_null());
        assert!(v["last_move"].is_null());
        assert_eq!(v["halfmove_clock"], 0);
        assert_eq!(v["move_count"], 0);
        assert!(v["draw_offer_from"].is_null());
        assert!(v["wxf_notice"].is_null());
        assert_eq!(v["phase"], "playing");
        assert!(v["outcome"].is_null());
    }

    #[test]
    fn action_json_deserialization_matches_contract() {
        let m: XiangqiAction =
            serde_json::from_value(json!({"action": "move", "from": [9, 1], "to": [7, 2]}))
                .unwrap();
        assert!(matches!(m, XiangqiAction::Move { from: [9, 1], to: [7, 2] }));

        let r: XiangqiAction = serde_json::from_value(json!({"action": "resign"})).unwrap();
        assert!(matches!(r, XiangqiAction::Resign));

        let o: XiangqiAction = serde_json::from_value(json!({"action": "offer_draw"})).unwrap();
        assert!(matches!(o, XiangqiAction::OfferDraw));

        let d: XiangqiAction =
            serde_json::from_value(json!({"action": "respond_draw", "accept": false})).unwrap();
        assert!(matches!(d, XiangqiAction::RespondDraw { accept: false }));
    }

    // ------------------------------------------------------------------------
    // Piece Movement & Blocking Tests
    // ------------------------------------------------------------------------

    #[test]
    fn general_palace_and_flying_general_rule() {
        let mut b = empty_board();
        put(&mut b, 0, 4, Side::Black, PieceKind::General);
        put(&mut b, 9, 3, Side::Red, PieceKind::General);
        put(&mut b, 5, 4, Side::Red, PieceKind::Soldier); // blocks flying general without checking Black
        let mut game = XiangqiGame::from_position(b, Side::Red);

        // Red general cannot leave palace (col 2 is outside)
        assert!(mv(&mut game, 0, [9, 3], [9, 2]).is_err());
        // Red general cannot move diagonally
        assert!(mv(&mut game, 0, [9, 3], [8, 4]).is_err());
        // Red general can move to (9, 4) because Soldier at (5, 4) blocks flying general
        mv(&mut game, 0, [9, 3], [9, 4]).unwrap();

        // Black general moves to (1, 4)
        mv(&mut game, 1, [0, 4], [1, 4]).unwrap();

        // Cross Soldier forward to (4, 4) first, then try moving off col 4 -> pinned by flying general!
        mv(&mut game, 0, [5, 4], [4, 4]).unwrap();
        mv(&mut game, 1, [1, 4], [0, 4]).unwrap();
        // Moving Soldier sideways off col 4 is ILLEGAL (exposes flying general!)
        assert!(mv(&mut game, 0, [4, 4], [4, 3]).is_err());
        // Advancing along col 4 is legal
        mv(&mut game, 0, [4, 4], [3, 4]).unwrap();
    }

    #[test]
    fn advisor_moves_diagonally_inside_palace_only() {
        let mut b = empty_board();
        put(&mut b, 0, 3, Side::Black, PieceKind::General);
        put(&mut b, 9, 4, Side::Red, PieceKind::General);
        put(&mut b, 8, 4, Side::Red, PieceKind::Advisor);
        put(&mut b, 5, 0, Side::Red, PieceKind::Chariot);
        let mut game = XiangqiGame::from_position(b, Side::Red);

        // Orthogonal illegal
        assert!(mv(&mut game, 0, [8, 4], [7, 4]).is_err());
        // Diagonal inside palace legal
        mv(&mut game, 0, [8, 4], [7, 3]).unwrap();
        mv(&mut game, 1, [0, 3], [1, 3]).unwrap();
        // Diagonal outside palace (6, 2) illegal
        assert!(mv(&mut game, 0, [7, 3], [6, 2]).is_err());
    }

    #[test]
    fn elephant_eye_blocking_and_cannot_cross_river() {
        let mut b = empty_board();
        put(&mut b, 0, 3, Side::Black, PieceKind::General);
        put(&mut b, 9, 4, Side::Red, PieceKind::General);
        put(&mut b, 7, 4, Side::Red, PieceKind::Elephant);
        put(&mut b, 6, 3, Side::Black, PieceKind::Soldier); // blocks elephant eye to (5, 2)
        let mut game = XiangqiGame::from_position(b, Side::Red);

        // Blocked eye -> (5, 2) illegal
        assert!(mv(&mut game, 0, [7, 4], [5, 2]).is_err());
        // Clear eye -> (5, 6) legal
        mv(&mut game, 0, [7, 4], [5, 6]).unwrap();
        mv(&mut game, 1, [0, 3], [1, 3]).unwrap();
        // Cannot cross river to (3, 4) or (3, 8)
        assert!(mv(&mut game, 0, [5, 6], [3, 4]).is_err());
        assert!(mv(&mut game, 0, [5, 6], [3, 8]).is_err());
    }

    #[test]
    fn horse_leg_blocking() {
        let mut b = empty_board();
        put(&mut b, 0, 4, Side::Black, PieceKind::General);
        put(&mut b, 9, 4, Side::Red, PieceKind::General);
        put(&mut b, 5, 4, Side::Red, PieceKind::Horse);
        put(&mut b, 4, 4, Side::Red, PieceKind::Soldier); // blocks upward horse leg
        put(&mut b, 5, 5, Side::Black, PieceKind::Soldier); // blocks rightward horse leg
        let mut game = XiangqiGame::from_position(b, Side::Red);

        // Blocked upward legs
        assert!(mv(&mut game, 0, [5, 4], [3, 3]).is_err());
        assert!(mv(&mut game, 0, [5, 4], [3, 5]).is_err());
        // Blocked rightward legs
        assert!(mv(&mut game, 0, [5, 4], [4, 6]).is_err());
        assert!(mv(&mut game, 0, [5, 4], [6, 6]).is_err());
        // Unblocked leftward leg -> legal
        mv(&mut game, 0, [5, 4], [4, 2]).unwrap();
    }

    #[test]
    fn cannon_screen_capture_and_non_capture() {
        let mut b = empty_board();
        put(&mut b, 0, 4, Side::Black, PieceKind::General);
        put(&mut b, 9, 3, Side::Red, PieceKind::General);
        put(&mut b, 5, 1, Side::Red, PieceKind::Cannon);
        put(&mut b, 5, 4, Side::Red, PieceKind::Soldier); // screen
        put(&mut b, 5, 7, Side::Black, PieceKind::Horse); // capturable behind 1 screen
        put(&mut b, 5, 8, Side::Black, PieceKind::Chariot); // behind 2 screens -> unreachable
        let mut game = XiangqiGame::from_position(b, Side::Red);

        // Cannot move to empty square past screen
        assert!(mv(&mut game, 0, [5, 1], [5, 5]).is_err());
        // Cannot capture behind 2 screens
        assert!(mv(&mut game, 0, [5, 1], [5, 8]).is_err());
        // Cannot capture without a screen
        put(&mut b, 2, 1, Side::Black, PieceKind::Horse);
        let mut g2 = XiangqiGame::from_position(b, Side::Red);
        assert!(mv(&mut g2, 0, [5, 1], [2, 1]).is_err());
        // CAN capture behind 1 screen
        mv(&mut game, 0, [5, 1], [5, 7]).unwrap();
        assert_eq!(
            game.board[5][7],
            Some(Piece::new(Side::Red, PieceKind::Cannon))
        );
    }

    #[test]
    fn soldier_river_and_no_backward() {
        let mut b = empty_board();
        put(&mut b, 0, 4, Side::Black, PieceKind::General);
        put(&mut b, 9, 3, Side::Red, PieceKind::General);
        put(&mut b, 5, 4, Side::Red, PieceKind::Soldier); // not yet crossed
        let mut game = XiangqiGame::from_position(b, Side::Red);

        // Before crossing river: cannot move sideways or backward
        assert!(mv(&mut game, 0, [5, 4], [5, 3]).is_err());
        assert!(mv(&mut game, 0, [5, 4], [6, 4]).is_err());
        // Cross river to (4, 4)
        mv(&mut game, 0, [5, 4], [4, 4]).unwrap();
        mv(&mut game, 1, [0, 4], [0, 5]).unwrap();
        // After crossing: cannot move backward, CAN move sideways
        assert!(mv(&mut game, 0, [4, 4], [5, 4]).is_err());
        mv(&mut game, 0, [4, 4], [4, 3]).unwrap();
    }

    // ------------------------------------------------------------------------
    // Endgame Detection: Checkmate, Stalemate (Loss!), Natural Limit, Material
    // ------------------------------------------------------------------------

    #[test]
    fn checkmate_wins_for_attacker() {
        let mut b = empty_board();
        // Double chariot back-rank checkmate setup
        put(&mut b, 0, 4, Side::Black, PieceKind::General);
        put(&mut b, 1, 0, Side::Red, PieceKind::Chariot); // controls row 1
        put(&mut b, 2, 8, Side::Red, PieceKind::Chariot); // will move to row 0 -> mate!
        put(&mut b, 9, 3, Side::Red, PieceKind::General);
        let mut game = XiangqiGame::from_position(b, Side::Red);

        mv(&mut game, 0, [2, 8], [0, 8]).unwrap();
        assert_eq!(game.phase(), Phase::Finished);
        let outcome = game.outcome().unwrap();
        assert_eq!(outcome.winners, vec![0]);
        assert!(!outcome.is_draw);
        assert_eq!(outcome.reason, "checkmate");
    }

    #[test]
    fn stalemate_is_loss_for_stalemated_player_in_xiangqi() {
        let mut b = empty_board();
        // Black General at (0, 3), Red General at (9, 4) blocks col 4!
        // Red Chariot at (2, 0) moves to (1, 0) -> blocks row 1!
        // Black General at (0, 3) is NOT in check, but cannot move to (0, 4) (flying general)
        // and cannot move to (1, 3) (attacked by Chariot at (1, 0)). 0 legal moves = stalemate!
        put(&mut b, 0, 3, Side::Black, PieceKind::General);
        put(&mut b, 9, 4, Side::Red, PieceKind::General);
        put(&mut b, 2, 0, Side::Red, PieceKind::Chariot);
        let mut game = XiangqiGame::from_position(b, Side::Red);

        mv(&mut game, 0, [2, 0], [1, 0]).unwrap();
        assert_eq!(game.phase(), Phase::Finished);
        let outcome = game.outcome().unwrap();
        assert_eq!(outcome.winners, vec![0]); // Black stalemated -> Red wins!
        assert!(!outcome.is_draw);
        assert_eq!(outcome.reason, "stalemate");
    }

    #[test]
    fn natural_move_limit_100_plies_without_capture_draws() {
        // Coprime cycle lengths 14 and 12 (lcm = 84 rounds = 168 plies) so no position repeats 3 times before ply 100.
        let red_loop: [[usize; 2]; 14] = [
            [5, 0], [5, 1], [5, 2], [6, 2], [7, 2], [8, 2], [9, 2],
            [9, 1], [9, 0], [8, 0], [7, 0], [6, 0], [6, 1], [5, 1],
        ];
        let black_loop: [[usize; 2]; 12] = [
            [4, 8], [4, 7], [4, 6], [3, 6], [2, 6], [1, 6],
            [0, 6], [0, 7], [0, 8], [1, 8], [2, 8], [3, 8],
        ];

        let mut b = empty_board();
        put(&mut b, 0, 4, Side::Black, PieceKind::General);
        put(&mut b, 9, 3, Side::Red, PieceKind::General);
        put(&mut b, red_loop[0][0], red_loop[0][1], Side::Red, PieceKind::Chariot);
        put(&mut b, black_loop[0][0], black_loop[0][1], Side::Black, PieceKind::Chariot);
        let mut game = XiangqiGame::from_position(b, Side::Red);

        let mut r_idx = 0usize;
        let mut b_idx = 0usize;
        for ply in 1..=100u32 {
            if ply % 2 == 1 {
                let from = red_loop[r_idx];
                r_idx = (r_idx + 1) % red_loop.len();
                let to = red_loop[r_idx];
                mv(&mut game, 0, from, to).unwrap();
            } else {
                let from = black_loop[b_idx];
                b_idx = (b_idx + 1) % black_loop.len();
                let to = black_loop[b_idx];
                mv(&mut game, 1, from, to).unwrap();
            }
            if ply < 100 {
                assert_eq!(game.phase(), Phase::Playing, "should still be playing at ply {ply}");
            }
        }

        assert_eq!(game.phase(), Phase::Finished);
        let outcome = game.outcome().unwrap();
        assert!(outcome.is_draw);
        assert_eq!(outcome.reason, "natural_move_limit");
        assert_eq!(game.halfmove_clock, 100);
    }

    #[test]
    fn insufficient_material_triggers_draw() {
        let mut b = empty_board();
        put(&mut b, 0, 4, Side::Black, PieceKind::General);
        put(&mut b, 9, 3, Side::Red, PieceKind::General);
        put(&mut b, 9, 5, Side::Red, PieceKind::Advisor);
        put(&mut b, 8, 4, Side::Black, PieceKind::Soldier); // last attacking piece
        let mut game = XiangqiGame::from_position(b, Side::Red);

        // Red Advisor captures last Soldier -> only Generals and Advisor left -> draw
        mv(&mut game, 0, [9, 5], [8, 4]).unwrap();
        assert_eq!(game.phase(), Phase::Finished);
        let outcome = game.outcome().unwrap();
        assert!(outcome.is_draw);
        assert_eq!(outcome.reason, "insufficient_material");
    }

    // ------------------------------------------------------------------------
    // WXF 2018 Repetition & Chess-Rule Regression Tests (Articles 19–20)
    // ------------------------------------------------------------------------

    #[test]
    fn wxf_perpetual_check_loses_on_fourth_occurrence_with_warning_on_third() {
        let mut b = empty_board();
        // Black General at (0, 4) oscillates between (0, 4) and (0, 5);
        // Red Chariot at (4, 3) oscillates between (4, 4) and (4, 5) checking every move!
        // Red General at (9, 3) avoids flying general.
        put(&mut b, 0, 4, Side::Black, PieceKind::General);
        put(&mut b, 1, 3, Side::Black, PieceKind::Advisor); // prevents (0,3)/(1,4) distractions
        put(&mut b, 9, 3, Side::Red, PieceKind::General);
        put(&mut b, 4, 3, Side::Red, PieceKind::Chariot);
        let mut game = XiangqiGame::from_position(b, Side::Red);

        // Enter cycle: Red checks at (4,4) -> P1 (occ 1)
        mv(&mut game, 0, [4, 3], [4, 4]).unwrap();
        assert_eq!(game.view(Viewer::Spectator).in_check, Some(Side::Black));

        // Cycle 1 -> P1 occ 2
        mv(&mut game, 1, [0, 4], [0, 5]).unwrap();
        mv(&mut game, 0, [4, 4], [4, 5]).unwrap();
        mv(&mut game, 1, [0, 5], [0, 4]).unwrap();
        mv(&mut game, 0, [4, 5], [4, 4]).unwrap();
        assert_eq!(game.phase(), Phase::Playing);
        assert!(game.view(Viewer::Spectator).wxf_notice.is_none());

        // Cycle 2 -> P1 occ 3: WARNING set, game still Playing!
        mv(&mut game, 1, [0, 4], [0, 5]).unwrap();
        mv(&mut game, 0, [4, 4], [4, 5]).unwrap();
        mv(&mut game, 1, [0, 5], [0, 4]).unwrap();
        mv(&mut game, 0, [4, 5], [4, 4]).unwrap();
        assert_eq!(game.phase(), Phase::Playing);
        assert!(
            game.view(Viewer::Spectator).wxf_notice.is_some(),
            "3rd occurrence should emit WXF warning"
        );

        // Cycle 3 -> P1 occ 4: Red perpetually checking -> Red LOSES!
        mv(&mut game, 1, [0, 4], [0, 5]).unwrap();
        mv(&mut game, 0, [4, 4], [4, 5]).unwrap();
        mv(&mut game, 1, [0, 5], [0, 4]).unwrap();
        mv(&mut game, 0, [4, 5], [4, 4]).unwrap();

        assert_eq!(game.phase(), Phase::Finished);
        let outcome = game.outcome().unwrap();
        assert!(!outcome.is_draw);
        assert_eq!(outcome.winners, vec![1]); // Black wins, Red loses!
        assert_eq!(outcome.reason, "wxf_perpetual_check");
    }

    #[test]
    fn wxf_perpetual_chase_unprotected_piece_loses() {
        let mut b = empty_board();
        // Black General safe at (0, 3) with Advisor at (1, 4) & Elephant at (0, 2);
        // Black Cannon at (2, 6) is UNPROTECTED and oscillates between (2, 6) and (2, 7).
        // Red Chariot at (5, 5) chases Cannon between (5, 6) and (5, 7) on every move!
        put(&mut b, 0, 3, Side::Black, PieceKind::General);
        put(&mut b, 1, 4, Side::Black, PieceKind::Advisor);
        put(&mut b, 2, 6, Side::Black, PieceKind::Cannon);
        put(&mut b, 9, 5, Side::Red, PieceKind::General);
        put(&mut b, 5, 5, Side::Red, PieceKind::Chariot);
        let mut game = XiangqiGame::from_position(b, Side::Red);

        // Enter cycle: Red chases Cannon at (2,6) -> occ 1
        mv(&mut game, 0, [5, 5], [5, 6]).unwrap();

        // 3 more full loops -> occ 2, occ 3 (warning), occ 4 (Red loses!)
        for loop_idx in 1..=3 {
            mv(&mut game, 1, [2, 6], [2, 7]).unwrap();
            mv(&mut game, 0, [5, 6], [5, 7]).unwrap();
            mv(&mut game, 1, [2, 7], [2, 6]).unwrap();
            mv(&mut game, 0, [5, 7], [5, 6]).unwrap();
            if loop_idx == 2 {
                assert_eq!(game.phase(), Phase::Playing);
                assert!(game.view(Viewer::Spectator).wxf_notice.is_some());
            }
        }

        assert_eq!(game.phase(), Phase::Finished);
        let outcome = game.outcome().unwrap();
        assert!(!outcome.is_draw);
        assert_eq!(outcome.winners, vec![1]);
        assert_eq!(outcome.reason, "wxf_perpetual_chase");
    }

    #[test]
    fn wxf_chased_piece_with_true_root_is_allowed_draw() {
        let mut b = empty_board();
        // Same setup as above, EXCEPT Black Chariot at (2, 8) protects Black Cannon on row 2
        // at BOTH (2, 6) and (2, 7) with a TRUE ROOT (if Red Chariot captures Cannon, Black Chariot recaptures)!
        put(&mut b, 0, 3, Side::Black, PieceKind::General);
        put(&mut b, 1, 4, Side::Black, PieceKind::Advisor);
        put(&mut b, 2, 6, Side::Black, PieceKind::Cannon);
        put(&mut b, 2, 8, Side::Black, PieceKind::Chariot); // TRUE ROOT on row 2!
        put(&mut b, 9, 5, Side::Red, PieceKind::General);
        put(&mut b, 5, 5, Side::Red, PieceKind::Chariot);
        let mut game = XiangqiGame::from_position(b, Side::Red);

        mv(&mut game, 0, [5, 5], [5, 6]).unwrap();
        for loop_idx in 1..=3 {
            mv(&mut game, 1, [2, 6], [2, 7]).unwrap();
            mv(&mut game, 0, [5, 6], [5, 7]).unwrap();
            mv(&mut game, 1, [2, 7], [2, 6]).unwrap();
            mv(&mut game, 0, [5, 7], [5, 6]).unwrap();
            if loop_idx < 3 {
                assert_eq!(game.phase(), Phase::Playing);
            }
        }

        assert_eq!(game.phase(), Phase::Finished);
        let outcome = game.outcome().unwrap();
        assert!(outcome.is_draw, "chasing true-rooted piece must be draw, got {:?}", outcome);
        assert_eq!(outcome.reason, "wxf_repetition_draw");
    }

    #[test]
    fn wxf_chased_piece_with_false_root_pinned_defender_loses() {
        let mut b = empty_board();
        // Black General at (0, 3), Black Chariot at (2, 3) is PINNED on col 3 by Red Chariot at (8, 3)!
        // Black Chariot at (2, 3) APPEARS to protect Black Cannon on row 2 at (2, 6) and (2, 7),
        // but it is a FALSE ROOT (假根) because moving off col 3 leaves Black General in check!
        put(&mut b, 0, 3, Side::Black, PieceKind::General);
        put(&mut b, 2, 3, Side::Black, PieceKind::Chariot); // PINNED defender = FALSE ROOT!
        put(&mut b, 2, 6, Side::Black, PieceKind::Cannon);
        put(&mut b, 8, 3, Side::Red, PieceKind::Chariot); // pins Black Chariot to Black General!
        put(&mut b, 9, 5, Side::Red, PieceKind::General);
        put(&mut b, 5, 5, Side::Red, PieceKind::Chariot); // chases Black Cannon
        let mut game = XiangqiGame::from_position(b, Side::Red);

        mv(&mut game, 0, [5, 5], [5, 6]).unwrap();
        for _ in 1..=3 {
            mv(&mut game, 1, [2, 6], [2, 7]).unwrap();
            mv(&mut game, 0, [5, 6], [5, 7]).unwrap();
            mv(&mut game, 1, [2, 7], [2, 6]).unwrap();
            mv(&mut game, 0, [5, 7], [5, 6]).unwrap();
        }

        assert_eq!(game.phase(), Phase::Finished);
        let outcome = game.outcome().unwrap();
        assert!(!outcome.is_draw, "chasing false-rooted piece must be forbidden loss");
        assert_eq!(outcome.winners, vec![1]);
        assert_eq!(outcome.reason, "wxf_perpetual_chase");
    }

    #[test]
    fn wxf_perpetual_chase_by_soldier_exception_is_draw() {
        let mut b = empty_board();
        // Red crossed Soldier chases unprotected Black Horse back and forth.
        // Under WXF 2018, Soldier chasing is ALWAYS allowed -> draw on 4th cycle!
        put(&mut b, 0, 3, Side::Black, PieceKind::General);
        put(&mut b, 1, 4, Side::Black, PieceKind::Advisor);
        put(&mut b, 3, 6, Side::Black, PieceKind::Chariot); // unprotected Chariot!
        put(&mut b, 9, 5, Side::Red, PieceKind::General);
        put(&mut b, 4, 5, Side::Red, PieceKind::Soldier); // crossed Soldier
        let mut game = XiangqiGame::from_position(b, Side::Red);

        // Red Soldier moves (4,5)->(4,6) attacking Black Chariot at (3,6)!
        // Wait: Chariot at (3,6) can move to (3,7), Red Soldier moves (4,6)->(4,7) attacking (3,7)!
        mv(&mut game, 0, [4, 5], [4, 6]).unwrap();
        for loop_idx in 1..=3 {
            mv(&mut game, 1, [3, 6], [3, 7]).unwrap();
            mv(&mut game, 0, [4, 6], [4, 7]).unwrap();
            mv(&mut game, 1, [3, 7], [3, 6]).unwrap();
            mv(&mut game, 0, [4, 7], [4, 6]).unwrap();
            if loop_idx < 3 {
                assert_eq!(game.phase(), Phase::Playing);
            }
        }

        assert_eq!(game.phase(), Phase::Finished);
        let outcome = game.outcome().unwrap();
        assert!(outcome.is_draw, "Soldier perpetual chase must be draw per WXF exception");
        assert_eq!(outcome.reason, "wxf_repetition_draw");
    }

    #[test]
    fn wxf_perpetual_chase_by_general_exception_is_draw() {
        let mut b = empty_board();
        // Red General chases unprotected Black Cannon inside Red palace -> WXF General exception = draw!
        put(&mut b, 0, 3, Side::Black, PieceKind::General);
        put(&mut b, 8, 4, Side::Black, PieceKind::Cannon);
        put(&mut b, 9, 5, Side::Red, PieceKind::General);
        let mut game = XiangqiGame::from_position(b, Side::Red);

        for cycle in 1..=3 {
            mv(&mut game, 0, [9, 5], [9, 4]).unwrap(); // General attacks Cannon at (8,4)
            mv(&mut game, 1, [8, 4], [8, 5]).unwrap(); // Cannon steps aside
            mv(&mut game, 0, [9, 4], [9, 5]).unwrap(); // General attacks Cannon at (8,5)
            mv(&mut game, 1, [8, 5], [8, 4]).unwrap(); // Cannon steps back -> returns to initial P0
            if cycle < 3 {
                assert_eq!(game.phase(), Phase::Playing);
            }
        }

        assert_eq!(game.phase(), Phase::Finished);
        let outcome = game.outcome().unwrap();
        assert!(outcome.is_draw, "General perpetual chase must be draw per WXF exception");
        assert_eq!(outcome.reason, "wxf_repetition_draw");
    }

    #[test]
    fn wxf_mutual_idle_draws_on_fourth_cycle_not_third() {
        let mut b = empty_board();
        put(&mut b, 0, 4, Side::Black, PieceKind::General);
        put(&mut b, 9, 3, Side::Red, PieceKind::General);
        put(&mut b, 5, 0, Side::Red, PieceKind::Chariot);
        put(&mut b, 4, 8, Side::Black, PieceKind::Chariot);
        let mut game = XiangqiGame::from_position(b, Side::Red);

        // Initial position P0 is occurrence 1.
        // Loop 1 -> P0 occurrence 2
        mv(&mut game, 0, [5, 0], [5, 1]).unwrap();
        mv(&mut game, 1, [4, 8], [4, 7]).unwrap();
        mv(&mut game, 0, [5, 1], [5, 0]).unwrap();
        mv(&mut game, 1, [4, 7], [4, 8]).unwrap();
        assert_eq!(game.phase(), Phase::Playing);

        // Loop 2 -> P0 occurrence 3: MUST NOT DRAW YET!
        mv(&mut game, 0, [5, 0], [5, 1]).unwrap();
        mv(&mut game, 1, [4, 8], [4, 7]).unwrap();
        mv(&mut game, 0, [5, 1], [5, 0]).unwrap();
        mv(&mut game, 1, [4, 7], [4, 8]).unwrap();
        assert_eq!(
            game.phase(),
            Phase::Playing,
            "WXF 2018 must NOT draw on 3rd occurrence!"
        );
        assert!(game.view(Viewer::Spectator).wxf_notice.is_some());

        // Loop 3 -> P0 occurrence 4: NOW draws!
        mv(&mut game, 0, [5, 0], [5, 1]).unwrap();
        mv(&mut game, 1, [4, 8], [4, 7]).unwrap();
        mv(&mut game, 0, [5, 1], [5, 0]).unwrap();
        mv(&mut game, 1, [4, 7], [4, 8]).unwrap();
        assert_eq!(game.phase(), Phase::Finished);
        let outcome = game.outcome().unwrap();
        assert!(outcome.is_draw);
        assert_eq!(outcome.reason, "wxf_repetition_draw");
    }

    #[test]
    fn wxf_both_sides_perpetual_check_is_draw() {
        let mut b = empty_board();
        // Mutual perpetual check (双方长将 / 解将还将):
        // - Black General (0,5), Red Cannon (8,5) checks Black iff 1 screen on col 5.
        // - Red General (9,3), Black Chariot (2,3) checks Red iff 0 blockers on col 3.
        // - Red Elephant oscillates (5,5) <-> (7,3); Black Cannon oscillates (4,3) <-> (4,5).
        // Every Black move resolves Red's check and checks Red; every Red move resolves Black's check and checks Black.
        put(&mut b, 0, 5, Side::Black, PieceKind::General);
        put(&mut b, 9, 3, Side::Red, PieceKind::General);
        put(&mut b, 8, 5, Side::Red, PieceKind::Cannon);
        put(&mut b, 2, 3, Side::Black, PieceKind::Chariot);
        put(&mut b, 5, 5, Side::Red, PieceKind::Elephant);
        put(&mut b, 4, 3, Side::Black, PieceKind::Cannon);
        let mut game = XiangqiGame::from_position(b, Side::Black);

        assert!(is_in_check(&game.board, Side::Black));
        assert!(!is_in_check(&game.board, Side::Red));

        for cycle in 1..=3 {
            mv(&mut game, 1, [4, 3], [4, 5]).unwrap(); // Black checks Red (uncovers Chariot at (2,3))
            assert_eq!(game.view(Viewer::Spectator).in_check, Some(Side::Red));
            mv(&mut game, 0, [5, 5], [7, 3]).unwrap(); // Red blocks col 3 & checks Black (col 5 has 1 screen)
            assert_eq!(game.view(Viewer::Spectator).in_check, Some(Side::Black));
            mv(&mut game, 1, [4, 5], [4, 3]).unwrap(); // Black clears col 5 & checks Red via screen (7,3)
            assert_eq!(game.view(Viewer::Spectator).in_check, Some(Side::Red));
            mv(&mut game, 0, [7, 3], [5, 5]).unwrap(); // Red clears col 3 screen & checks Black (col 5 has 1 screen)
            assert_eq!(game.view(Viewer::Spectator).in_check, Some(Side::Black));

            if cycle < 3 {
                assert_eq!(game.phase(), Phase::Playing);
            }
            if cycle == 2 {
                assert!(game.view(Viewer::Spectator).wxf_notice.is_some());
            }
        }

        assert_eq!(game.phase(), Phase::Finished);
        let outcome = game.outcome().unwrap();
        assert!(outcome.is_draw, "both sides perpetual check must draw on 4th cycle");
        assert_eq!(outcome.reason, "wxf_repetition_draw");
    }

    #[test]
    fn wxf_one_check_one_idle_is_allowed_draw() {
        let mut b = empty_board();
        // Red alternates Check (4,3)->(4,4) and Idle (4,4)->(4,3) = 一将一闲 -> draw on 4th cycle.
        put(&mut b, 0, 4, Side::Black, PieceKind::General);
        put(&mut b, 1, 3, Side::Black, PieceKind::Advisor);
        put(&mut b, 9, 3, Side::Red, PieceKind::General);
        put(&mut b, 4, 3, Side::Red, PieceKind::Chariot);
        let mut game = XiangqiGame::from_position(b, Side::Red);

        for cycle in 1..=3 {
            mv(&mut game, 0, [4, 3], [4, 4]).unwrap(); // Check
            mv(&mut game, 1, [0, 4], [0, 5]).unwrap(); // Evade
            mv(&mut game, 0, [4, 4], [4, 3]).unwrap(); // Idle
            mv(&mut game, 1, [0, 5], [0, 4]).unwrap(); // Idle
            if cycle < 3 {
                assert_eq!(game.phase(), Phase::Playing);
            }
        }

        assert_eq!(game.phase(), Phase::Finished);
        let outcome = game.outcome().unwrap();
        assert!(outcome.is_draw, "one-check-one-idle must be draw per WXF 2018");
        assert_eq!(outcome.reason, "wxf_repetition_draw");
    }

    #[test]
    fn wxf_one_check_one_chase_is_allowed_draw() {
        let mut b = empty_board();
        // Red alternates Check on (0,4) and Chase on unprotected Black Cannon (2,5) = 一将一捉 -> draw on 4th cycle.
        put(&mut b, 0, 4, Side::Black, PieceKind::General);
        put(&mut b, 1, 3, Side::Black, PieceKind::Advisor);
        put(&mut b, 2, 5, Side::Black, PieceKind::Cannon);
        put(&mut b, 9, 3, Side::Red, PieceKind::General);
        put(&mut b, 5, 5, Side::Red, PieceKind::Chariot);
        let mut game = XiangqiGame::from_position(b, Side::Red);

        for cycle in 1..=3 {
            mv(&mut game, 0, [5, 5], [5, 4]).unwrap(); // Check
            assert_eq!(game.view(Viewer::Spectator).in_check, Some(Side::Black));
            mv(&mut game, 1, [0, 4], [0, 5]).unwrap(); // Evade
            mv(&mut game, 0, [5, 4], [5, 5]).unwrap(); // Chase unprotected Cannon at (2,5)
            assert_eq!(game.view(Viewer::Spectator).in_check, None);
            mv(&mut game, 1, [0, 5], [0, 4]).unwrap(); // Return
            if cycle < 3 {
                assert_eq!(game.phase(), Phase::Playing);
            }
        }

        assert_eq!(game.phase(), Phase::Finished);
        let outcome = game.outcome().unwrap();
        assert!(outcome.is_draw, "one-check-one-chase must be draw per WXF 2018");
        assert_eq!(outcome.reason, "wxf_repetition_draw");
    }

    #[test]
    fn wxf_perpetual_mate_threat_is_allowed_draw() {
        let mut b = empty_board();
        // Perpetual mate threat (长杀): Red Chariot at (3,0)/(4,0) threatens immediate checkmate at (0,0) every move.
        put(&mut b, 0, 3, Side::Black, PieceKind::General);
        put(&mut b, 2, 5, Side::Black, PieceKind::Chariot);
        put(&mut b, 9, 4, Side::Red, PieceKind::General);
        put(&mut b, 1, 8, Side::Red, PieceKind::Chariot);
        put(&mut b, 3, 0, Side::Red, PieceKind::Chariot);
        let mut game = XiangqiGame::from_position(b, Side::Red);

        let before = game.board;
        let after = apply_move_copy(&before, (3, 0), (4, 0));
        assert_eq!(classify_move(&before, &after, Side::Red), MoveClass::MateThreat);

        for cycle in 1..=3 {
            mv(&mut game, 0, [3, 0], [4, 0]).unwrap();
            mv(&mut game, 1, [2, 5], [2, 6]).unwrap();
            mv(&mut game, 0, [4, 0], [3, 0]).unwrap();
            mv(&mut game, 1, [2, 6], [2, 5]).unwrap();
            if cycle < 3 {
                assert_eq!(game.phase(), Phase::Playing);
            }
        }

        assert_eq!(game.phase(), Phase::Finished);
        let outcome = game.outcome().unwrap();
        assert!(outcome.is_draw, "perpetual mate threat (长杀) must draw per WXF 2018");
        assert_eq!(outcome.reason, "wxf_repetition_draw");
    }

    #[test]
    fn wxf_chased_piece_with_mate_guard_false_root_loses() {
        let mut b = empty_board();
        // Mate-guard false root (杀着假根):
        // - Black General (0,3), Red General (9,4) blocks col 4, Red Chariot (1,0) controls row 1.
        // - Black Chariot (0,6) guards (0,5) against back-rank mate from Red Chariot (4,5)->(0,5)
        //   AND appears to protect Black Cannon on col 6 at (2,6) and (3,6).
        // - If Red Chariot captures Black Cannon and Black Chariot leaves (0,6) to recapture,
        //   Red Chariot (4,5)->(0,5) delivers immediate unstoppable checkmate -> FALSE ROOT!
        put(&mut b, 0, 3, Side::Black, PieceKind::General);
        put(&mut b, 0, 6, Side::Black, PieceKind::Chariot);
        put(&mut b, 2, 6, Side::Black, PieceKind::Cannon);
        put(&mut b, 9, 4, Side::Red, PieceKind::General);
        put(&mut b, 1, 0, Side::Red, PieceKind::Chariot);
        put(&mut b, 4, 5, Side::Red, PieceKind::Chariot);
        put(&mut b, 3, 7, Side::Red, PieceKind::Chariot);
        let mut game = XiangqiGame::from_position(b, Side::Red);

        for cycle in 1..=3 {
            mv(&mut game, 0, [3, 7], [2, 7]).unwrap(); // chases (2,6)
            mv(&mut game, 1, [2, 6], [3, 6]).unwrap(); // escapes to (3,6)
            mv(&mut game, 0, [2, 7], [3, 7]).unwrap(); // chases (3,6)
            mv(&mut game, 1, [3, 6], [2, 6]).unwrap(); // returns to (2,6) -> back to P0
            if cycle < 3 {
                assert_eq!(game.phase(), Phase::Playing);
            }
        }

        assert_eq!(game.phase(), Phase::Finished);
        let outcome = game.outcome().unwrap();
        assert!(!outcome.is_draw, "mate-guard false root must be adjudicated as forbidden chase loss");
        assert_eq!(outcome.winners, vec![1]);
        assert_eq!(outcome.reason, "wxf_perpetual_chase");
    }

    #[test]
    fn wxf_mutual_exchange_chariot_vs_chariot_is_allowed_draw() {
        let mut b = empty_board();
        // Red Chariot repeatedly offers equal-class mutual exchange (兑车) against Black Chariot -> draw!
        put(&mut b, 0, 3, Side::Black, PieceKind::General);
        put(&mut b, 1, 4, Side::Black, PieceKind::Advisor);
        put(&mut b, 3, 6, Side::Black, PieceKind::Chariot);
        put(&mut b, 9, 5, Side::Red, PieceKind::General);
        put(&mut b, 6, 6, Side::Red, PieceKind::Chariot);
        let mut game = XiangqiGame::from_position(b, Side::Red);

        for cycle in 1..=3 {
            mv(&mut game, 0, [6, 6], [6, 7]).unwrap();
            mv(&mut game, 1, [3, 6], [3, 7]).unwrap(); // mutual Chariot attack (兑)
            mv(&mut game, 0, [6, 7], [6, 6]).unwrap();
            mv(&mut game, 1, [3, 7], [3, 6]).unwrap(); // mutual Chariot attack (兑)
            if cycle < 3 {
                assert_eq!(game.phase(), Phase::Playing);
            }
        }

        assert_eq!(game.phase(), Phase::Finished);
        let outcome = game.outcome().unwrap();
        assert!(outcome.is_draw, "mutual exchange (兑) must draw per WXF 2018");
        assert_eq!(outcome.reason, "wxf_repetition_draw");
    }

    #[test]
    fn wxf_chasing_uncrossed_soldier_is_allowed_draw() {
        let mut b = empty_board();
        // Black Soldier at (3, 6) has NOT crossed river; chasing it is NOT an illegal chase under WXF 2018.
        put(&mut b, 0, 3, Side::Black, PieceKind::General);
        put(&mut b, 1, 4, Side::Black, PieceKind::Advisor);
        put(&mut b, 3, 6, Side::Black, PieceKind::Soldier); // uncrossed!
        put(&mut b, 9, 5, Side::Red, PieceKind::General);
        put(&mut b, 5, 5, Side::Red, PieceKind::Chariot);
        let mut game = XiangqiGame::from_position(b, Side::Red);

        for cycle in 1..=3 {
            mv(&mut game, 0, [5, 5], [5, 6]).unwrap(); // aims at uncrossed Soldier (3,6)
            mv(&mut game, 1, [0, 3], [0, 4]).unwrap();
            mv(&mut game, 0, [5, 6], [5, 5]).unwrap();
            mv(&mut game, 1, [0, 4], [0, 3]).unwrap();
            if cycle < 3 {
                assert_eq!(game.phase(), Phase::Playing);
            }
        }

        assert_eq!(game.phase(), Phase::Finished);
        let outcome = game.outcome().unwrap();
        assert!(outcome.is_draw, "chasing uncrossed soldier must draw per WXF 2018");
        assert_eq!(outcome.reason, "wxf_repetition_draw");
    }

    #[test]
    fn resign_draw_offer_and_timeout() {
        // Resign
        let mut g1 = XiangqiGame::new();
        g1.apply(0, XiangqiAction::Resign).unwrap();
        assert_eq!(g1.phase(), Phase::Finished);
        assert_eq!(g1.outcome().unwrap().winners, vec![1]);
        assert_eq!(g1.outcome().unwrap().reason, "resign");

        // Draw offer / decline / accept
        let mut g2 = XiangqiGame::new();
        g2.apply(0, XiangqiAction::OfferDraw).unwrap();
        assert_eq!(g2.view(Viewer::Spectator).draw_offer_from, Some(0));
        g2.apply(1, XiangqiAction::RespondDraw { accept: false }).unwrap();
        assert_eq!(g2.phase(), Phase::Playing);
        g2.apply(1, XiangqiAction::OfferDraw).unwrap();
        g2.apply(0, XiangqiAction::RespondDraw { accept: true }).unwrap();
        assert_eq!(g2.phase(), Phase::Finished);
        assert!(g2.outcome().unwrap().is_draw);

        // Timeout & disconnect timeout
        let mut g3 = XiangqiGame::new();
        g3.on_timeout(1).unwrap();
        assert_eq!(g3.outcome().unwrap().winners, vec![0]);
        assert_eq!(g3.outcome().unwrap().reason, "timeout");

        let mut g4 = XiangqiGame::new();
        g4.on_disconnect_timeout(0).unwrap();
        assert_eq!(g4.outcome().unwrap().winners, vec![1]);
        assert_eq!(g4.outcome().unwrap().reason, "disconnect_timeout");
    }

    #[test]
    fn has_mate_in_one_recognizes_stalemate_win() {
        let mut b = empty_board();
        put(&mut b, 0, 3, Side::Black, PieceKind::General);
        put(&mut b, 9, 4, Side::Red, PieceKind::General);
        // Red Chariot slides (3,4) -> (1,4): not check, yet leaves Black General at (0,3)
        // with zero legal moves (困毙 stalemate-in-one).
        put(&mut b, 3, 4, Side::Red, PieceKind::Chariot);
        assert!(has_mate_in_one(&b, Side::Red));
    }
}
