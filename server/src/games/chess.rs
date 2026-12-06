use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::games::{Game, GameError, GameEvent, GameOutcome, Phase, Seat, Viewer};

pub const BOARD_DIM: usize = 8;
pub const FIFTY_MOVE_HALFMOVES: u32 = 100;
const MAX_DRAW_OFFERS_PER_SEAT: u8 = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChessSide {
    White,
    Black,
}

impl ChessSide {
    pub const fn seat(self) -> Seat {
        match self {
            Self::White => 0,
            Self::Black => 1,
        }
    }

    pub const fn from_seat(seat: Seat) -> Option<Self> {
        match seat {
            0 => Some(Self::White),
            1 => Some(Self::Black),
            _ => None,
        }
    }

    pub const fn opposite(self) -> Self {
        match self {
            Self::White => Self::Black,
            Self::Black => Self::White,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChessPieceKind {
    King,
    Queen,
    Rook,
    Bishop,
    Knight,
    Pawn,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ChessPiece {
    pub side: ChessSide,
    pub kind: ChessPieceKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
struct CastlingRights {
    white_king: bool,
    white_queen: bool,
    black_king: bool,
    black_queen: bool,
}

impl CastlingRights {
    const fn all() -> Self {
        Self {
            white_king: true,
            white_queen: true,
            black_king: true,
            black_queen: true,
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum ChessAction {
    Move {
        from: [u8; 2],
        to: [u8; 2],
        #[serde(default)]
        promotion: Option<ChessPieceKind>,
    },
    Resign,
    OfferDraw,
    RespondDraw {
        accept: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChessLastMove {
    pub from: [u8; 2],
    pub to: [u8; 2],
    pub captured: Option<ChessPiece>,
    pub promotion: Option<ChessPieceKind>,
    pub castle: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChessLegalMove {
    pub from: [u8; 2],
    pub to: [u8; 2],
    pub needs_promotion: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChessView {
    pub board: Vec<Vec<Option<ChessPiece>>>,
    pub current_turn: Option<Seat>,
    pub in_check: Option<ChessSide>,
    pub last_move: Option<ChessLastMove>,
    pub legal_moves: Vec<ChessLegalMove>,
    pub halfmove_clock: u32,
    pub move_count: u32,
    pub draw_offer_from: Option<Seat>,
    pub phase: Phase,
    pub outcome: Option<GameOutcome>,
}

type Board = [[Option<ChessPiece>; BOARD_DIM]; BOARD_DIM];

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct PositionKey {
    board: Board,
    turn: ChessSide,
    castling: CastlingRights,
    en_passant: Option<[u8; 2]>,
}

#[derive(Debug, Clone)]
pub struct ChessGame {
    board: Board,
    turn: ChessSide,
    castling: CastlingRights,
    en_passant: Option<[u8; 2]>,
    halfmove_clock: u32,
    move_count: u32,
    last_move: Option<ChessLastMove>,
    draw_offer_from: Option<Seat>,
    draw_offers_made: [u8; 2],
    position_counts: HashMap<PositionKey, u8>,
    phase: Phase,
    outcome: Option<GameOutcome>,
}

impl Default for ChessGame {
    fn default() -> Self {
        Self::new()
    }
}

impl ChessGame {
    pub fn new() -> Self {
        let mut board: Board = [[None; BOARD_DIM]; BOARD_DIM];
        let back_rank = [
            ChessPieceKind::Rook,
            ChessPieceKind::Knight,
            ChessPieceKind::Bishop,
            ChessPieceKind::Queen,
            ChessPieceKind::King,
            ChessPieceKind::Bishop,
            ChessPieceKind::Knight,
            ChessPieceKind::Rook,
        ];
        for (col, kind) in back_rank.iter().copied().enumerate() {
            board[0][col] = Some(ChessPiece {
                side: ChessSide::Black,
                kind,
            });
            board[1][col] = Some(ChessPiece {
                side: ChessSide::Black,
                kind: ChessPieceKind::Pawn,
            });
            board[6][col] = Some(ChessPiece {
                side: ChessSide::White,
                kind: ChessPieceKind::Pawn,
            });
            board[7][col] = Some(ChessPiece {
                side: ChessSide::White,
                kind,
            });
        }

        let mut game = Self {
            board,
            turn: ChessSide::White,
            castling: CastlingRights::all(),
            en_passant: None,
            halfmove_clock: 0,
            move_count: 0,
            last_move: None,
            draw_offer_from: None,
            draw_offers_made: [0; 2],
            position_counts: HashMap::new(),
            phase: Phase::Playing,
            outcome: None,
        };
        let key = game.position_key();
        game.position_counts.insert(key, 1);
        game
    }

    fn find_king(board: &Board, side: ChessSide) -> Option<[usize; 2]> {
        for (r, row) in board.iter().enumerate() {
            for (c, cell) in row.iter().enumerate() {
                if let Some(p) = cell
                    && p.side == side
                    && p.kind == ChessPieceKind::King
                {
                    return Some([r, c]);
                }
            }
        }
        None
    }

    fn is_square_attacked(board: &Board, target: [usize; 2], by_side: ChessSide) -> bool {
        let [tr, tc] = target;

        // Pawn attacks: a pawn of `by_side` attacks `target` diagonally forward.
        // White pawns move -1 in row (so they attack from tr + 1); Black pawns move +1 (attack from tr - 1).
        let pawn_row_opt = match by_side {
            ChessSide::White => tr.checked_add(1).filter(|&r| r < BOARD_DIM),
            ChessSide::Black => tr.checked_sub(1),
        };
        if let Some(pr) = pawn_row_opt {
            for dc in [-1isize, 1] {
                if let Some(pc) = tc.checked_add_signed(dc).filter(|&c| c < BOARD_DIM)
                    && let Some(p) = board[pr][pc]
                    && p.side == by_side
                    && p.kind == ChessPieceKind::Pawn
                {
                    return true;
                }
            }
        }

        // Knight attacks
        const KNIGHT_DELTAS: [(isize, isize); 8] = [
            (-2, -1),
            (-2, 1),
            (-1, -2),
            (-1, 2),
            (1, -2),
            (1, 2),
            (2, -1),
            (2, 1),
        ];
        for (dr, dc) in KNIGHT_DELTAS {
            if let (Some(nr), Some(nc)) = (
                tr.checked_add_signed(dr).filter(|&r| r < BOARD_DIM),
                tc.checked_add_signed(dc).filter(|&c| c < BOARD_DIM),
            ) && let Some(p) = board[nr][nc]
                && p.side == by_side
                && p.kind == ChessPieceKind::Knight
            {
                return true;
            }
        }

        // King attacks (adjacent squares)
        for dr in -1isize..=1 {
            for dc in -1isize..=1 {
                if dr == 0 && dc == 0 {
                    continue;
                }
                if let (Some(nr), Some(nc)) = (
                    tr.checked_add_signed(dr).filter(|&r| r < BOARD_DIM),
                    tc.checked_add_signed(dc).filter(|&c| c < BOARD_DIM),
                ) && let Some(p) = board[nr][nc]
                    && p.side == by_side
                    && p.kind == ChessPieceKind::King
                {
                    return true;
                }
            }
        }

        // Orthogonal rays (Rook / Queen)
        const ORTHO_DIRS: [(isize, isize); 4] = [(-1, 0), (1, 0), (0, -1), (0, 1)];
        for (dr, dc) in ORTHO_DIRS {
            let mut r = tr as isize + dr;
            let mut c = tc as isize + dc;
            while (0..BOARD_DIM as isize).contains(&r) && (0..BOARD_DIM as isize).contains(&c) {
                if let Some(p) = board[r as usize][c as usize] {
                    if p.side == by_side
                        && matches!(p.kind, ChessPieceKind::Rook | ChessPieceKind::Queen)
                    {
                        return true;
                    }
                    break;
                }
                r += dr;
                c += dc;
            }
        }

        // Diagonal rays (Bishop / Queen)
        const DIAG_DIRS: [(isize, isize); 4] = [(-1, -1), (-1, 1), (1, -1), (1, 1)];
        for (dr, dc) in DIAG_DIRS {
            let mut r = tr as isize + dr;
            let mut c = tc as isize + dc;
            while (0..BOARD_DIM as isize).contains(&r) && (0..BOARD_DIM as isize).contains(&c) {
                if let Some(p) = board[r as usize][c as usize] {
                    if p.side == by_side
                        && matches!(p.kind, ChessPieceKind::Bishop | ChessPieceKind::Queen)
                    {
                        return true;
                    }
                    break;
                }
                r += dr;
                c += dc;
            }
        }

        false
    }

    fn is_in_check(board: &Board, side: ChessSide) -> bool {
        let Some(king_pos) = Self::find_king(board, side) else {
            return false;
        };
        Self::is_square_attacked(board, king_pos, side.opposite())
    }

    fn apply_board_move(
        board: &Board,
        from: [usize; 2],
        to: [usize; 2],
        en_passant: Option<[u8; 2]>,
        promotion: Option<ChessPieceKind>,
    ) -> (Board, Option<ChessPiece>, Option<String>) {
        let mut next = *board;
        let mut moving = next[from[0]][from[1]].expect("source piece exists");
        let mut captured = next[to[0]][to[1]];
        let mut castle = None;

        // En passant capture
        if moving.kind == ChessPieceKind::Pawn
            && let Some(ep) = en_passant
            && [to[0] as u8, to[1] as u8] == ep
            && from[1] != to[1]
            && captured.is_none()
        {
            captured = next[from[0]][to[1]].take();
        }

        // Castling rook relocation
        if moving.kind == ChessPieceKind::King && from[0] == to[0] && from[1].abs_diff(to[1]) == 2 {
            if to[1] == 6 {
                let rook = next[from[0]][7].take();
                next[from[0]][5] = rook;
                castle = Some("kingside".to_string());
            } else if to[1] == 2 {
                let rook = next[from[0]][0].take();
                next[from[0]][3] = rook;
                castle = Some("queenside".to_string());
            }
        }

        // Promotion
        if moving.kind == ChessPieceKind::Pawn && (to[0] == 0 || to[0] == 7) {
            moving.kind = promotion.unwrap_or(ChessPieceKind::Queen);
        }

        next[from[0]][from[1]] = None;
        next[to[0]][to[1]] = Some(moving);
        (next, captured, castle)
    }

    fn legal_moves_for(&self, side: ChessSide) -> Vec<ChessLegalMove> {
        let mut moves = Vec::new();
        for r in 0..BOARD_DIM {
            for c in 0..BOARD_DIM {
                let Some(piece) = self.board[r][c] else {
                    continue;
                };
                if piece.side != side {
                    continue;
                }
                let mut pseudo = Vec::new();
                match piece.kind {
                    ChessPieceKind::Pawn => {
                        let dir: isize = if side == ChessSide::White { -1 } else { 1 };
                        let start_row: usize = if side == ChessSide::White { 6 } else { 1 };
                        if let Some(nr) = r.checked_add_signed(dir).filter(|&x| x < BOARD_DIM) {
                            if self.board[nr][c].is_none() {
                                pseudo.push([nr, c]);
                                if r == start_row
                                    && let Some(nr2) =
                                        nr.checked_add_signed(dir).filter(|&x| x < BOARD_DIM)
                                    && self.board[nr2][c].is_none()
                                {
                                    pseudo.push([nr2, c]);
                                }
                            }
                            for dc in [-1isize, 1] {
                                if let Some(nc) = c.checked_add_signed(dc).filter(|&x| x < BOARD_DIM)
                                {
                                    let enemy_here =
                                        self.board[nr][nc].is_some_and(|p| p.side != side);
                                    let is_ep = self.en_passant == Some([nr as u8, nc as u8]);
                                    if enemy_here || is_ep {
                                        pseudo.push([nr, nc]);
                                    }
                                }
                            }
                        }
                    }
                    ChessPieceKind::Knight => {
                        for (dr, dc) in [
                            (-2, -1),
                            (-2, 1),
                            (-1, -2),
                            (-1, 2),
                            (1, -2),
                            (1, 2),
                            (2, -1),
                            (2, 1),
                        ] {
                            if let (Some(nr), Some(nc)) = (
                                r.checked_add_signed(dr).filter(|&x| x < BOARD_DIM),
                                c.checked_add_signed(dc).filter(|&x| x < BOARD_DIM),
                            ) && self.board[nr][nc].is_none_or(|p| p.side != side)
                            {
                                pseudo.push([nr, nc]);
                            }
                        }
                    }
                    ChessPieceKind::Bishop | ChessPieceKind::Rook | ChessPieceKind::Queen => {
                        let dirs: &[(isize, isize)] = match piece.kind {
                            ChessPieceKind::Bishop => &[(-1, -1), (-1, 1), (1, -1), (1, 1)],
                            ChessPieceKind::Rook => &[(-1, 0), (1, 0), (0, -1), (0, 1)],
                            _ => &[
                                (-1, -1),
                                (-1, 1),
                                (1, -1),
                                (1, 1),
                                (-1, 0),
                                (1, 0),
                                (0, -1),
                                (0, 1),
                            ],
                        };
                        for &(dr, dc) in dirs {
                            let mut nr = r as isize + dr;
                            let mut nc = c as isize + dc;
                            while (0..BOARD_DIM as isize).contains(&nr)
                                && (0..BOARD_DIM as isize).contains(&nc)
                            {
                                let (ur, uc) = (nr as usize, nc as usize);
                                match self.board[ur][uc] {
                                    None => pseudo.push([ur, uc]),
                                    Some(occ) => {
                                        if occ.side != side {
                                            pseudo.push([ur, uc]);
                                        }
                                        break;
                                    }
                                }
                                nr += dr;
                                nc += dc;
                            }
                        }
                    }
                    ChessPieceKind::King => {
                        for dr in -1isize..=1 {
                            for dc in -1isize..=1 {
                                if dr == 0 && dc == 0 {
                                    continue;
                                }
                                if let (Some(nr), Some(nc)) = (
                                    r.checked_add_signed(dr).filter(|&x| x < BOARD_DIM),
                                    c.checked_add_signed(dc).filter(|&x| x < BOARD_DIM),
                                ) && self.board[nr][nc].is_none_or(|p| p.side != side)
                                {
                                    pseudo.push([nr, nc]);
                                }
                            }
                        }
                        // Castling checks
                        let home_row = if side == ChessSide::White { 7 } else { 0 };
                        let (can_k, can_q) = match side {
                            ChessSide::White => {
                                (self.castling.white_king, self.castling.white_queen)
                            }
                            ChessSide::Black => {
                                (self.castling.black_king, self.castling.black_queen)
                            }
                        };
                        let enemy = side.opposite();
                        if r == home_row
                            && c == 4
                            && !Self::is_square_attacked(&self.board, [home_row, 4], enemy)
                        {
                            if can_k
                                && self.board[home_row][5].is_none()
                                && self.board[home_row][6].is_none()
                                && self.board[home_row][7]
                                    == Some(ChessPiece {
                                        side,
                                        kind: ChessPieceKind::Rook,
                                    })
                                && !Self::is_square_attacked(&self.board, [home_row, 5], enemy)
                                && !Self::is_square_attacked(&self.board, [home_row, 6], enemy)
                            {
                                pseudo.push([home_row, 6]);
                            }
                            if can_q
                                && self.board[home_row][1].is_none()
                                && self.board[home_row][2].is_none()
                                && self.board[home_row][3].is_none()
                                && self.board[home_row][0]
                                    == Some(ChessPiece {
                                        side,
                                        kind: ChessPieceKind::Rook,
                                    })
                                && !Self::is_square_attacked(&self.board, [home_row, 3], enemy)
                                && !Self::is_square_attacked(&self.board, [home_row, 2], enemy)
                            {
                                pseudo.push([home_row, 2]);
                            }
                        }
                    }
                }

                for to in pseudo {
                    let (next_board, _, _) =
                        Self::apply_board_move(&self.board, [r, c], to, self.en_passant, None);
                    if !Self::is_in_check(&next_board, side) {
                        let needs_promotion =
                            piece.kind == ChessPieceKind::Pawn && (to[0] == 0 || to[0] == 7);
                        moves.push(ChessLegalMove {
                            from: [r as u8, c as u8],
                            to: [to[0] as u8, to[1] as u8],
                            needs_promotion,
                        });
                    }
                }
            }
        }
        moves
    }

    fn has_legal_en_passant(&self) -> bool {
        let Some([er, ec]) = self.en_passant else {
            return false;
        };
        let (er, ec) = (usize::from(er), usize::from(ec));
        let pawn_row_opt = match self.turn {
            ChessSide::White => er.checked_add(1).filter(|&r| r < BOARD_DIM),
            ChessSide::Black => er.checked_sub(1),
        };
        let Some(pr) = pawn_row_opt else {
            return false;
        };
        for dc in [-1isize, 1] {
            if let Some(pc) = ec.checked_add_signed(dc).filter(|&c| c < BOARD_DIM)
                && self.board[pr][pc]
                    == Some(ChessPiece {
                        side: self.turn,
                        kind: ChessPieceKind::Pawn,
                    })
            {
                let (next_board, _, _) =
                    Self::apply_board_move(&self.board, [pr, pc], [er, ec], self.en_passant, None);
                if !Self::is_in_check(&next_board, self.turn) {
                    return true;
                }
            }
        }
        false
    }

    fn position_key(&self) -> PositionKey {
        PositionKey {
            board: self.board,
            turn: self.turn,
            castling: self.castling,
            en_passant: if self.has_legal_en_passant() {
                self.en_passant
            } else {
                None
            },
        }
    }

    fn is_insufficient_material(&self) -> bool {
        let mut minors: Vec<(ChessSide, ChessPieceKind, usize)> = Vec::new();
        for (r, row) in self.board.iter().enumerate() {
            for (c, cell) in row.iter().enumerate() {
                let Some(p) = cell else {
                    continue;
                };
                match p.kind {
                    ChessPieceKind::King => {}
                    ChessPieceKind::Pawn | ChessPieceKind::Rook | ChessPieceKind::Queen => {
                        return false;
                    }
                    ChessPieceKind::Bishop | ChessPieceKind::Knight => {
                        minors.push((p.side, p.kind, (r + c) % 2));
                    }
                }
            }
        }
        if minors.len() <= 1 {
            return true;
        }
        if let Some((_, first_kind, first_color)) = minors.first().copied()
            && first_kind == ChessPieceKind::Bishop
        {
            return minors
                .iter()
                .all(|(_, kind, color)| *kind == ChessPieceKind::Bishop && *color == first_color);
        }
        false
    }

    fn side_has_only_king(&self, side: ChessSide) -> bool {
        self.board.iter().flatten().all(|cell| {
            !matches!(
                cell,
                Some(p) if p.side == side && p.kind != ChessPieceKind::King
            )
        })
    }

    fn finish_win(&mut self, winner: Seat, reason: &str, events: &mut Vec<GameEvent>) {
        let outcome = GameOutcome {
            winners: vec![winner],
            is_draw: false,
            voided: false,
            reason: reason.to_string(),
            scores: None,
        };
        self.draw_offer_from = None;
        self.phase = Phase::Finished;
        self.outcome = Some(outcome.clone());
        events.push(GameEvent {
            kind: "game_over".into(),
            payload: json!(outcome),
        });
    }

    fn finish_draw(&mut self, reason: &str, events: &mut Vec<GameEvent>) {
        let outcome = GameOutcome {
            winners: vec![],
            is_draw: true,
            voided: false,
            reason: reason.to_string(),
            scores: None,
        };
        self.draw_offer_from = None;
        self.phase = Phase::Finished;
        self.outcome = Some(outcome.clone());
        events.push(GameEvent {
            kind: "game_over".into(),
            payload: json!(outcome),
        });
    }

    fn finish_timeout(
        &mut self,
        seat: Seat,
        event_kind: &str,
        reason: &str,
    ) -> Result<Vec<GameEvent>, GameError> {
        if self.phase == Phase::Finished {
            return Ok(Vec::new());
        }
        let Some(side) = ChessSide::from_seat(seat) else {
            return Err(GameError::InvalidSeat(seat));
        };
        let winner_side = side.opposite();
        let winner = winner_side.seat();
        let mut events = vec![GameEvent {
            kind: event_kind.into(),
            payload: json!({ "seat": seat }),
        }];
        if self.side_has_only_king(winner_side) || self.is_insufficient_material() {
            self.finish_draw("timeout_insufficient_material", &mut events);
        } else {
            self.finish_win(winner, reason, &mut events);
        }
        Ok(events)
    }
}

impl Game for ChessGame {
    type Action = ChessAction;
    type View = ChessView;

    fn apply(&mut self, seat: Seat, action: Self::Action) -> Result<Vec<GameEvent>, GameError> {
        if self.phase == Phase::Finished {
            return Err(GameError::AlreadyFinished);
        }
        let Some(actor_side) = ChessSide::from_seat(seat) else {
            return Err(GameError::InvalidSeat(seat));
        };

        match action {
            ChessAction::Resign => {
                let winner = actor_side.opposite().seat();
                let mut events = vec![GameEvent {
                    kind: "resigned".into(),
                    payload: json!({ "seat": seat }),
                }];
                self.finish_win(winner, "resign", &mut events);
                Ok(events)
            }
            ChessAction::OfferDraw => {
                if self.draw_offer_from.is_some() {
                    return Err(GameError::IllegalMove("draw offer already pending".into()));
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
            ChessAction::RespondDraw { accept } => {
                let Some(offerer) = self.draw_offer_from else {
                    return Err(GameError::IllegalMove("no pending draw offer".into()));
                };
                if offerer == seat {
                    return Err(GameError::IllegalMove(
                        "cannot respond to your own draw offer".into(),
                    ));
                }
                self.draw_offer_from = None;
                if accept {
                    let mut events = vec![GameEvent {
                        kind: "draw_accepted".into(),
                        payload: json!({ "seat": seat }),
                    }];
                    self.finish_draw("agreement", &mut events);
                    Ok(events)
                } else {
                    Ok(vec![GameEvent {
                        kind: "draw_declined".into(),
                        payload: json!({ "seat": seat }),
                    }])
                }
            }
            ChessAction::Move {
                from,
                to,
                promotion,
            } => {
                if self.turn != actor_side {
                    return Err(GameError::NotYourTurn);
                }
                let legal = self.legal_moves_for(actor_side);
                let Some(matched) = legal.iter().find(|m| m.from == from && m.to == to) else {
                    return Err(GameError::IllegalMove(format!(
                        "illegal chess move {:?} -> {:?}",
                        from, to
                    )));
                };

                let chosen_promo = if matched.needs_promotion {
                    let kind = promotion.unwrap_or(ChessPieceKind::Queen);
                    if !matches!(
                        kind,
                        ChessPieceKind::Queen
                            | ChessPieceKind::Rook
                            | ChessPieceKind::Bishop
                            | ChessPieceKind::Knight
                    ) {
                        return Err(GameError::IllegalMove("invalid promotion piece".into()));
                    }
                    Some(kind)
                } else {
                    None
                };

                let from_u = [usize::from(from[0]), usize::from(from[1])];
                let to_u = [usize::from(to[0]), usize::from(to[1])];
                let moved_piece = self.board[from_u[0]][from_u[1]].expect("legal move piece");

                let (next_board, captured, castle) = Self::apply_board_move(
                    &self.board,
                    from_u,
                    to_u,
                    self.en_passant,
                    chosen_promo,
                );
                self.board = next_board;

                // Update castling rights
                if moved_piece.kind == ChessPieceKind::King {
                    match actor_side {
                        ChessSide::White => {
                            self.castling.white_king = false;
                            self.castling.white_queen = false;
                        }
                        ChessSide::Black => {
                            self.castling.black_king = false;
                            self.castling.black_queen = false;
                        }
                    }
                }
                for sq in [from, to] {
                    match sq {
                        [7, 0] => self.castling.white_queen = false,
                        [7, 7] => self.castling.white_king = false,
                        [0, 0] => self.castling.black_queen = false,
                        [0, 7] => self.castling.black_king = false,
                        _ => {}
                    }
                }

                // Update en passant target
                self.en_passant =
                    if moved_piece.kind == ChessPieceKind::Pawn && from[0].abs_diff(to[0]) == 2 {
                        Some([(from[0] + to[0]) / 2, from[1]])
                    } else {
                        None
                    };

                // Update clocks & clear stale draw offer
                if moved_piece.kind == ChessPieceKind::Pawn || captured.is_some() {
                    self.halfmove_clock = 0;
                } else {
                    self.halfmove_clock += 1;
                }
                self.move_count += 1;
                self.draw_offer_from = None;
                self.last_move = Some(ChessLastMove {
                    from,
                    to,
                    captured,
                    promotion: chosen_promo,
                    castle: castle.clone(),
                });

                self.turn = actor_side.opposite();

                let key = self.position_key();
                let rep_count = self.position_counts.entry(key).or_insert(0);
                *rep_count += 1;
                let reps = *rep_count;

                let mut events = vec![GameEvent {
                    kind: "chess_moved".into(),
                    payload: json!({
                        "seat": seat,
                        "from": from,
                        "to": to,
                        "promotion": chosen_promo,
                        "castle": castle,
                    }),
                }];

                let next_legal = self.legal_moves_for(self.turn);
                let in_check = Self::is_in_check(&self.board, self.turn);

                if next_legal.is_empty() {
                    if in_check {
                        self.finish_win(seat, "checkmate", &mut events);
                    } else {
                        self.finish_draw("stalemate", &mut events);
                    }
                } else if self.is_insufficient_material() {
                    self.finish_draw("insufficient_material", &mut events);
                } else if self.halfmove_clock >= FIFTY_MOVE_HALFMOVES {
                    self.finish_draw("fifty_move_rule", &mut events);
                } else if reps >= 3 {
                    self.finish_draw("threefold_repetition", &mut events);
                }

                Ok(events)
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
        let board = self.board.iter().map(|row| row.to_vec()).collect();
        let current_turn = if self.phase == Phase::Playing {
            Some(self.turn.seat())
        } else {
            None
        };
        let in_check = if self.phase == Phase::Playing && Self::is_in_check(&self.board, self.turn)
        {
            Some(self.turn)
        } else {
            None
        };
        let legal_moves = match (self.phase, viewer) {
            (Phase::Playing, Viewer::Player { seat }) if seat == self.turn.seat() => {
                self.legal_moves_for(self.turn)
            }
            _ => Vec::new(),
        };

        ChessView {
            board,
            current_turn,
            in_check,
            last_move: self.last_move.clone(),
            legal_moves,
            halfmove_clock: self.halfmove_clock,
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
            Some(self.turn.seat())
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

    fn mv(from: [u8; 2], to: [u8; 2]) -> ChessAction {
        ChessAction::Move {
            from,
            to,
            promotion: None,
        }
    }

    #[test]
    fn initial_position_has_20_legal_moves_for_white() {
        let game = ChessGame::new();
        let v0 = game.view(Viewer::Player { seat: 0 });
        assert_eq!(v0.legal_moves.len(), 20);
        let v1 = game.view(Viewer::Player { seat: 1 });
        assert!(v1.legal_moves.is_empty());
        let vs = game.view(Viewer::Spectator);
        assert!(vs.legal_moves.is_empty());
    }

    #[test]
    fn fools_mate_triggers_checkmate() {
        let mut g = ChessGame::new();
        // 1. f3 e5 2. g4 Qh4#
        g.apply(0, mv([6, 5], [5, 5])).unwrap();
        g.apply(1, mv([1, 4], [3, 4])).unwrap();
        g.apply(0, mv([6, 6], [4, 6])).unwrap();
        g.apply(1, mv([0, 3], [4, 7])).unwrap();
        assert_eq!(g.phase(), Phase::Finished);
        let out = g.outcome().unwrap();
        assert_eq!(out.winners, vec![1]);
        assert_eq!(out.reason, "checkmate");
    }

    #[test]
    fn castling_kingside_and_blocked_through_check() {
        let mut g = ChessGame::new();
        // Clear f1, g1 via Nf3, e4, Be2
        g.apply(0, mv([7, 6], [5, 5])).unwrap(); // Nf3
        g.apply(1, mv([1, 0], [2, 0])).unwrap(); // a6
        g.apply(0, mv([6, 4], [4, 4])).unwrap(); // e4
        g.apply(1, mv([1, 1], [2, 1])).unwrap(); // b6
        g.apply(0, mv([7, 5], [6, 4])).unwrap(); // Be2
        g.apply(1, mv([1, 2], [2, 2])).unwrap(); // c6
        // O-O: e1(7,4) -> g1(7,6)
        g.apply(0, mv([7, 4], [7, 6])).unwrap();
        assert_eq!(
            g.board[7][6],
            Some(ChessPiece {
                side: ChessSide::White,
                kind: ChessPieceKind::King
            })
        );
        assert_eq!(
            g.board[7][5],
            Some(ChessPiece {
                side: ChessSide::White,
                kind: ChessPieceKind::Rook
            })
        );
        assert_eq!(g.last_move.as_ref().unwrap().castle.as_deref(), Some("kingside"));

        // Verify cannot castle through an attacked square
        let mut g2 = ChessGame::new();
        g2.board = [[None; BOARD_DIM]; BOARD_DIM];
        g2.board[7][4] = Some(ChessPiece { side: ChessSide::White, kind: ChessPieceKind::King });
        g2.board[7][7] = Some(ChessPiece { side: ChessSide::White, kind: ChessPieceKind::Rook });
        g2.board[0][4] = Some(ChessPiece { side: ChessSide::Black, kind: ChessPieceKind::King });
        g2.board[0][5] = Some(ChessPiece { side: ChessSide::Black, kind: ChessPieceKind::Rook }); // attacks f1(7,5)
        let err = g2.apply(0, mv([7, 4], [7, 6]));
        assert!(err.is_err(), "castling through attacked f1 must be rejected");
    }

    #[test]
    fn en_passant_capture_and_promotion() {
        let mut g = ChessGame::new();
        // 1. e4 a6 2. e5 d5 3. exd6 e.p.
        g.apply(0, mv([6, 4], [4, 4])).unwrap();
        g.apply(1, mv([1, 0], [2, 0])).unwrap();
        g.apply(0, mv([4, 4], [3, 4])).unwrap();
        g.apply(1, mv([1, 3], [3, 3])).unwrap();
        assert_eq!(g.en_passant, Some([2, 3]));
        g.apply(0, mv([3, 4], [2, 3])).unwrap();
        assert!(g.board[3][3].is_none(), "en passant captured black pawn");
        assert_eq!(
            g.board[2][3],
            Some(ChessPiece {
                side: ChessSide::White,
                kind: ChessPieceKind::Pawn
            })
        );

        // Promotion to Knight
        let mut gp = ChessGame::new();
        gp.board = [[None; BOARD_DIM]; BOARD_DIM];
        gp.board[7][4] = Some(ChessPiece { side: ChessSide::White, kind: ChessPieceKind::King });
        gp.board[0][7] = Some(ChessPiece { side: ChessSide::Black, kind: ChessPieceKind::King });
        gp.board[1][0] = Some(ChessPiece { side: ChessSide::White, kind: ChessPieceKind::Pawn });
        gp.apply(
            0,
            ChessAction::Move {
                from: [1, 0],
                to: [0, 0],
                promotion: Some(ChessPieceKind::Knight),
            },
        )
        .unwrap();
        assert_eq!(
            gp.board[0][0],
            Some(ChessPiece {
                side: ChessSide::White,
                kind: ChessPieceKind::Knight
            })
        );
    }

    #[test]
    fn stalemate_and_insufficient_material_and_threefold_draw() {
        // Stalemate: Black king at a8(0,0), White queen at c7(1,2), White king at b6(2,1) -> move Qc6(2,2) -> wait: move Qc7 from b7
        let mut gs = ChessGame::new();
        gs.board = [[None; BOARD_DIM]; BOARD_DIM];
        gs.board[0][0] = Some(ChessPiece { side: ChessSide::Black, kind: ChessPieceKind::King });
        gs.board[2][1] = Some(ChessPiece { side: ChessSide::White, kind: ChessPieceKind::King });
        gs.board[3][2] = Some(ChessPiece { side: ChessSide::White, kind: ChessPieceKind::Queen });
        gs.castling = CastlingRights::default();
        gs.apply(0, mv([3, 2], [1, 2])).unwrap(); // Qc7 -> Black king trapped at a8, not in check!
        assert_eq!(gs.phase(), Phase::Finished);
        assert!(gs.outcome().unwrap().is_draw);
        assert_eq!(gs.outcome().unwrap().reason, "stalemate");

        // Threefold repetition via knights shuffling
        let mut gr = ChessGame::new();
        for _ in 0..2 {
            gr.apply(0, mv([7, 6], [5, 5])).unwrap();
            gr.apply(1, mv([0, 6], [2, 5])).unwrap();
            gr.apply(0, mv([5, 5], [7, 6])).unwrap();
            gr.apply(1, mv([2, 5], [0, 6])).unwrap();
        }
        assert_eq!(gr.phase(), Phase::Finished);
        assert!(gr.outcome().unwrap().is_draw);
        assert_eq!(gr.outcome().unwrap().reason, "threefold_repetition");
    }

    #[test]
    fn insufficient_material_and_timeout_draw_rules() {
        // Same-color bishops on both sides (K+B vs K+B on dark squares) => automatic draw.
        let mut sb = ChessGame::new();
        sb.board = [[None; BOARD_DIM]; BOARD_DIM];
        sb.castling = CastlingRights::default();
        sb.board[7][4] = Some(ChessPiece { side: ChessSide::White, kind: ChessPieceKind::King });
        sb.board[0][4] = Some(ChessPiece { side: ChessSide::Black, kind: ChessPieceKind::King });
        sb.board[6][5] = Some(ChessPiece { side: ChessSide::White, kind: ChessPieceKind::Bishop }); // (6+5)%2=1
        sb.board[1][2] = Some(ChessPiece { side: ChessSide::Black, kind: ChessPieceKind::Bishop }); // (1+2)%2=1
        assert!(sb.is_insufficient_material());

        // Same-color bishops on the same side (K+BB same color vs K) => automatic draw.
        sb.board[1][2] = None;
        sb.board[5][4] = Some(ChessPiece { side: ChessSide::White, kind: ChessPieceKind::Bishop }); // (5+4)%2=1
        assert!(sb.is_insufficient_material());

        // Opposite-color bishops (K+B dark vs K+B light) => NOT insufficient material.
        let mut ob = ChessGame::new();
        ob.board = [[None; BOARD_DIM]; BOARD_DIM];
        ob.castling = CastlingRights::default();
        ob.board[7][4] = Some(ChessPiece { side: ChessSide::White, kind: ChessPieceKind::King });
        ob.board[0][4] = Some(ChessPiece { side: ChessSide::Black, kind: ChessPieceKind::King });
        ob.board[6][5] = Some(ChessPiece { side: ChessSide::White, kind: ChessPieceKind::Bishop }); // dark
        ob.board[1][3] = Some(ChessPiece { side: ChessSide::Black, kind: ChessPieceKind::Bishop }); // light
        assert!(!ob.is_insufficient_material());

        // Timeout when opponent only has bare King (White K vs Black K+Q, Black times out) => draw!
        let mut to_draw = ChessGame::new();
        to_draw.board = [[None; BOARD_DIM]; BOARD_DIM];
        to_draw.castling = CastlingRights::default();
        to_draw.board[7][4] = Some(ChessPiece { side: ChessSide::White, kind: ChessPieceKind::King });
        to_draw.board[0][4] = Some(ChessPiece { side: ChessSide::Black, kind: ChessPieceKind::King });
        to_draw.board[1][4] = Some(ChessPiece { side: ChessSide::Black, kind: ChessPieceKind::Queen });
        to_draw.apply(0, ChessAction::OfferDraw).unwrap();
        assert_eq!(to_draw.draw_offer_from, Some(0));
        to_draw.on_timeout(1).unwrap();
        assert_eq!(to_draw.phase(), Phase::Finished);
        assert!(to_draw.outcome().unwrap().is_draw);
        assert_eq!(to_draw.outcome().unwrap().reason, "timeout_insufficient_material");
        assert_eq!(to_draw.draw_offer_from, None);
    }
}
