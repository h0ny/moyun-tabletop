use std::collections::VecDeque;
use std::sync::OnceLock;

use rand::seq::SliceRandom;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::games::junqi::{
    preset_layout, resolve_combat, BattleSummary, JunqiAction, LegalTargets, NodeKind, PieceKind,
    PieceView, Preset, AUTO_DRAW_NO_CAPTURE_PLIES, MAX_TIMEOUTS, SETUP_SLOTS,
};
use crate::games::{Game, GameError, GameEvent, GameOutcome, Phase, Seat, Viewer};

pub const SEAT_COUNT: usize = 2;
pub const HALF_SIZE: usize = 30;
pub const NODE_COUNT: usize = SEAT_COUNT * HALF_SIZE; // 60 nodes (2 halves of 6x5)
const MAX_SETUP_ACTIONS_PER_SEAT: u16 = 300;
const MAX_DRAW_OFFERS_PER_SEAT: u8 = 10;

const CAMP_COORDS: [(usize, usize); 5] = [(1, 1), (1, 3), (2, 2), (3, 1), (3, 3)];
const HQ_COORDS: [(usize, usize); 2] = [(5, 1), (5, 3)];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Piece {
    id: u16,
    seat: Seat,
    kind: PieceKind,
    revealed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Junqi2View {
    pub stage: Phase,
    pub my_seat: Option<Seat>,
    pub current_turn: Option<Seat>,
    pub setup_ready: [bool; SEAT_COUNT],
    pub eliminated: [bool; SEAT_COUNT],
    pub timeouts: [u8; SEAT_COUNT],
    pub commander_dead: [bool; SEAT_COUNT],
    pub pieces: Vec<PieceView>,
    pub legal_targets: Vec<LegalTargets>,
    pub last_battle: Option<BattleSummary>,
    pub no_capture_plies: u32,
    pub total_plies: u32,
    pub draw_offer_from: Option<Seat>,
    pub draw_accepted: [bool; SEAT_COUNT],
    pub phase: Phase,
    pub outcome: Option<GameOutcome>,
}

#[derive(Debug)]
struct BoardGraph2 {
    node_kinds: [NodeKind; NODE_COUNT],
    road_neighbors: Vec<Vec<u16>>,
    rail_neighbors: Vec<Vec<u16>>,
    rail_lines: Vec<Vec<u16>>,
    node_rail_lines: Vec<Vec<(usize, usize)>>,
    is_rail: [bool; NODE_COUNT],
}

pub const fn half_node(seat: Seat, row: usize, col: usize) -> u16 {
    (seat * HALF_SIZE + row * 5 + col) as u16
}

pub fn decode_half_node(node: u16) -> Option<(Seat, usize, usize)> {
    let idx = usize::from(node);
    if idx >= NODE_COUNT {
        return None;
    }
    let seat = idx / HALF_SIZE;
    let rem = idx % HALF_SIZE;
    Some((seat, rem / 5, rem % 5))
}

fn board_graph() -> &'static BoardGraph2 {
    static GRAPH: OnceLock<BoardGraph2> = OnceLock::new();
    GRAPH.get_or_init(BoardGraph2::build)
}

impl BoardGraph2 {
    fn build() -> Self {
        let mut node_kinds = [NodeKind::Post; NODE_COUNT];
        for seat in 0..SEAT_COUNT {
            for &(r, c) in &CAMP_COORDS {
                node_kinds[usize::from(half_node(seat, r, c))] = NodeKind::Camp;
            }
            for &(r, c) in &HQ_COORDS {
                node_kinds[usize::from(half_node(seat, r, c))] = NodeKind::Hq;
            }
        }

        let mut road_neighbors = vec![Vec::new(); NODE_COUNT];
        let mut add_road = |a: u16, b: u16| {
            let (ai, bi) = (usize::from(a), usize::from(b));
            if !road_neighbors[ai].contains(&b) {
                road_neighbors[ai].push(b);
            }
            if !road_neighbors[bi].contains(&a) {
                road_neighbors[bi].push(a);
            }
        };

        // Per-half 6x5 orthogonal roads + camp 8-way diagonals
        for seat in 0..SEAT_COUNT {
            for r in 0..6 {
                for c in 0..5 {
                    let cur = half_node(seat, r, c);
                    if c + 1 < 5 {
                        add_road(cur, half_node(seat, r, c + 1));
                    }
                    if r + 1 < 6 {
                        add_road(cur, half_node(seat, r + 1, c));
                    }
                }
            }
            for &(cr, cc) in &CAMP_COORDS {
                let camp = half_node(seat, cr, cc);
                for (dr, dc) in [(-1isize, -1isize), (-1, 1), (1, -1), (1, 1)] {
                    let nr = (cr as isize + dr) as usize;
                    let nc = (cc as isize + dc) as usize;
                    add_road(camp, half_node(seat, nr, nc));
                }
            }
        }

        // Frontline bridges across the mountain border (山界): ONLY columns 0, 2, 4 connect!
        // Seat 0's col c faces Seat 1's col (4 - c).
        for &(c0, c1) in &[(0usize, 4usize), (2, 2), (4, 0)] {
            add_road(half_node(0, 0, c0), half_node(1, 0, c1));
        }

        // Railroad lines:
        // 1) Horizontal rails per half: row 0 (5 nodes) and row 4 (5 nodes)
        // 2) Continuous vertical outer rails across both halves (10 nodes each)
        // 3) Center frontline rail bridge connecting (0,0,2) <-> (1,0,2)
        let mut rail_lines: Vec<Vec<u16>> = Vec::new();
        for seat in 0..SEAT_COUNT {
            rail_lines.push((0..5).map(|c| half_node(seat, 0, c)).collect());
            rail_lines.push((0..5).map(|c| half_node(seat, 4, c)).collect());
        }
        // Left outer vertical rail: Seat 0 col 0 (row 4..=0) -> Seat 1 col 4 (row 0..=4)
        let mut left_rail = Vec::with_capacity(10);
        for r in (0..=4).rev() {
            left_rail.push(half_node(0, r, 0));
        }
        for r in 0..=4 {
            left_rail.push(half_node(1, r, 4));
        }
        rail_lines.push(left_rail);

        // Right outer vertical rail: Seat 0 col 4 (row 4..=0) -> Seat 1 col 0 (row 0..=4)
        let mut right_rail = Vec::with_capacity(10);
        for r in (0..=4).rev() {
            right_rail.push(half_node(0, r, 4));
        }
        for r in 0..=4 {
            right_rail.push(half_node(1, r, 0));
        }
        rail_lines.push(right_rail);

        // Center bridge rail (cols 1 & 3 are mountain barriers!)
        rail_lines.push(vec![half_node(0, 0, 2), half_node(1, 0, 2)]);

        let mut rail_neighbors = vec![Vec::new(); NODE_COUNT];
        let mut node_rail_lines = vec![Vec::new(); NODE_COUNT];
        let mut is_rail = [false; NODE_COUNT];

        for (line_idx, line) in rail_lines.iter().enumerate() {
            for (pos, &node) in line.iter().enumerate() {
                let idx = usize::from(node);
                is_rail[idx] = true;
                node_rail_lines[idx].push((line_idx, pos));
                if pos > 0 {
                    let prev = line[pos - 1];
                    rail_neighbors[idx].push(prev);
                    rail_neighbors[usize::from(prev)].push(node);
                }
            }
        }
        for list in &mut rail_neighbors {
            list.sort_unstable();
            list.dedup();
        }
        for list in &mut road_neighbors {
            list.sort_unstable();
            list.dedup();
        }

        Self {
            node_kinds,
            road_neighbors,
            rail_neighbors,
            rail_lines,
            node_rail_lines,
            is_rail,
        }
    }
}

fn validate_setup_placement(seat: Seat, node: u16, kind: PieceKind) -> Result<(), GameError> {
    let Some((node_seat, row, col)) = decode_half_node(node) else {
        return Err(GameError::IllegalMove("setup node out of bounds".into()));
    };
    if node_seat != seat {
        return Err(GameError::IllegalMove(
            "setup node belongs to opponent".into(),
        ));
    }
    if board_graph().node_kinds[usize::from(node)] == NodeKind::Camp {
        return Err(GameError::IllegalMove(
            "camps must remain empty during setup".into(),
        ));
    }
    match kind {
        PieceKind::Flag if !(row == 5 && (col == 1 || col == 3)) => {
            return Err(GameError::IllegalMove(
                "flag must be placed in one of your two HQs".into(),
            ));
        }
        PieceKind::Mine if row < 4 => {
            return Err(GameError::IllegalMove(
                "mines must be placed in the back two rows".into(),
            ));
        }
        PieceKind::Bomb if row == 0 => {
            return Err(GameError::IllegalMove(
                "bombs cannot be placed on the frontline".into(),
            ));
        }
        _ => {}
    }
    Ok(())
}

#[derive(Debug, Clone)]
pub struct Junqi2Game {
    board: [Option<Piece>; NODE_COUNT],
    phase: Phase,
    current_turn: Option<Seat>,
    setup_ready: [bool; SEAT_COUNT],
    eliminated: [bool; SEAT_COUNT],
    timeouts: [u8; SEAT_COUNT],
    commander_dead: [bool; SEAT_COUNT],
    last_battle: Option<BattleSummary>,
    no_capture_plies: u32,
    total_plies: u32,
    draw_offer_from: Option<Seat>,
    draw_accepted: [bool; SEAT_COUNT],
    setup_actions: [u16; SEAT_COUNT],
    draw_offers_made: [u8; SEAT_COUNT],
    outcome: Option<GameOutcome>,
}

impl Default for Junqi2Game {
    fn default() -> Self {
        Self::new()
    }
}

impl Junqi2Game {
    pub fn new() -> Self {
        let mut game = Self {
            board: [None; NODE_COUNT],
            phase: Phase::Setup,
            current_turn: None,
            setup_ready: [false; SEAT_COUNT],
            eliminated: [false; SEAT_COUNT],
            timeouts: [0; SEAT_COUNT],
            commander_dead: [false; SEAT_COUNT],
            last_battle: None,
            no_capture_plies: 0,
            total_plies: 0,
            draw_offer_from: None,
            draw_accepted: [false; SEAT_COUNT],
            setup_actions: [0; SEAT_COUNT],
            draw_offers_made: [0; SEAT_COUNT],
            outcome: None,
        };
        for seat in 0..SEAT_COUNT {
            game.apply_preset_unchecked(seat, Preset::Standard);
        }
        game
    }

    fn apply_preset_unchecked(&mut self, seat: Seat, preset: Preset) {
        let start = seat * HALF_SIZE;
        for slot in &mut self.board[start..start + HALF_SIZE] {
            *slot = None;
        }
        let layout = preset_layout(preset);
        for (idx, (&(r, c), &kind)) in SETUP_SLOTS.iter().zip(layout.iter()).enumerate() {
            let node = half_node(seat, r, c);
            self.board[usize::from(node)] = Some(Piece {
                id: (seat * 32 + idx + 1) as u16,
                seat,
                kind,
                revealed: false,
            });
        }
    }

    fn shuffle_piece_ids(&mut self) {
        let mut rng = rand::thread_rng();
        for seat in 0..SEAT_COUNT {
            let nodes: Vec<usize> = self
                .board
                .iter()
                .enumerate()
                .filter_map(|(i, p)| p.filter(|pc| pc.seat == seat).map(|_| i))
                .collect();
            let mut ids: Vec<u16> = (1..=nodes.len() as u16)
                .map(|k| (seat * 32) as u16 + k)
                .collect();
            ids.shuffle(&mut rng);
            for (node_idx, new_id) in nodes.into_iter().zip(ids) {
                if let Some(ref mut piece) = self.board[node_idx] {
                    piece.id = new_id;
                }
            }
        }
    }

    fn validate_seat(seat: Seat) -> Result<(), GameError> {
        if seat >= SEAT_COUNT {
            return Err(GameError::InvalidSeat(seat));
        }
        Ok(())
    }

    fn can_piece_move(&self, node: u16, piece: Piece) -> bool {
        if piece.kind.is_inherently_immobile() {
            return false;
        }
        board_graph().node_kinds[usize::from(node)] != NodeKind::Hq
    }

    fn can_enter_node(&self, seat: Seat, target: u16) -> bool {
        let idx = usize::from(target);
        match self.board[idx] {
            None => true,
            Some(occ) => occ.seat != seat && board_graph().node_kinds[idx] != NodeKind::Camp,
        }
    }

    fn try_push_rail_step(&self, seat: Seat, next: u16, targets: &mut Vec<u16>) -> bool {
        let idx = usize::from(next);
        match self.board[idx] {
            None => {
                targets.push(next);
                true
            }
            Some(occ) => {
                if occ.seat != seat && board_graph().node_kinds[idx] != NodeKind::Camp {
                    targets.push(next);
                }
                false
            }
        }
    }

    fn legal_targets_from(&self, seat: Seat, from: u16) -> Vec<u16> {
        let Some(Some(piece)) = self.board.get(usize::from(from)).copied() else {
            return Vec::new();
        };
        if piece.seat != seat || !self.can_piece_move(from, piece) {
            return Vec::new();
        }

        let graph = board_graph();
        let from_idx = usize::from(from);
        let mut targets = Vec::new();

        for &next in &graph.road_neighbors[from_idx] {
            if self.can_enter_node(seat, next) {
                targets.push(next);
            }
        }

        if graph.is_rail[from_idx] {
            if piece.kind == PieceKind::Engineer {
                let mut visited = [false; NODE_COUNT];
                let mut queue = VecDeque::new();
                visited[from_idx] = true;
                queue.push_back(from);
                while let Some(curr) = queue.pop_front() {
                    for &next in &graph.rail_neighbors[usize::from(curr)] {
                        let next_idx = usize::from(next);
                        if visited[next_idx] {
                            continue;
                        }
                        visited[next_idx] = true;
                        match self.board[next_idx] {
                            None => {
                                targets.push(next);
                                queue.push_back(next);
                            }
                            Some(occ) => {
                                if occ.seat != seat && graph.node_kinds[next_idx] != NodeKind::Camp
                                {
                                    targets.push(next);
                                }
                            }
                        }
                    }
                }
            } else {
                for &(line_idx, pos) in &graph.node_rail_lines[from_idx] {
                    let line = &graph.rail_lines[line_idx];
                    for &next in line[..pos].iter().rev() {
                        if !self.try_push_rail_step(seat, next, &mut targets) {
                            break;
                        }
                    }
                    for &next in &line[pos + 1..] {
                        if !self.try_push_rail_step(seat, next, &mut targets) {
                            break;
                        }
                    }
                }
            }
        }

        targets.sort_unstable();
        targets.dedup();
        targets
    }

    fn all_legal_targets(&self, seat: Seat) -> Vec<LegalTargets> {
        let mut res = Vec::new();
        for (idx, slot) in self.board.iter().enumerate() {
            if let Some(piece) = slot
                && piece.seat == seat
            {
                let targets = self.legal_targets_from(seat, idx as u16);
                if !targets.is_empty() {
                    res.push(LegalTargets {
                        from: idx as u16,
                        targets,
                    });
                }
            }
        }
        res
    }

    fn reveal_seat_flag(&mut self, seat: Seat, events: &mut Vec<GameEvent>) -> bool {
        if self.commander_dead[seat] {
            return false;
        }
        self.commander_dead[seat] = true;
        for (node_id, slot) in self.board.iter_mut().enumerate() {
            if let Some(piece) = slot
                && piece.seat == seat
                && piece.kind == PieceKind::Flag
            {
                piece.revealed = true;
                events.push(GameEvent {
                    kind: "flag_revealed".into(),
                    payload: json!({ "seat": seat, "node_id": node_id }),
                });
                return true;
            }
        }
        false
    }

    fn finish_loss(&mut self, loser: Seat, reason: &str, events: &mut Vec<GameEvent>) {
        if self.phase == Phase::Finished {
            return;
        }
        self.eliminated[loser] = true;
        for slot in &mut self.board {
            if slot.is_some_and(|p| p.seat == loser) {
                *slot = None;
            }
        }
        let winner = 1 - loser;
        let outcome = GameOutcome {
            winners: vec![winner],
            is_draw: false,
            voided: false,
            reason: reason.to_string(),
            scores: None,
        };
        self.draw_offer_from = None;
        self.draw_accepted = [false; SEAT_COUNT];
        self.phase = Phase::Finished;
        self.current_turn = None;
        self.outcome = Some(outcome.clone());
        events.push(GameEvent {
            kind: "seat_eliminated".into(),
            payload: json!({ "seat": loser, "reason": reason }),
        });
        events.push(GameEvent {
            kind: "game_over".into(),
            payload: json!(outcome),
        });
    }

    fn finish_draw(&mut self, reason: &str, events: &mut Vec<GameEvent>) {
        if self.phase == Phase::Finished {
            return;
        }
        let outcome = GameOutcome {
            winners: vec![],
            is_draw: true,
            voided: false,
            reason: reason.to_string(),
            scores: None,
        };
        self.draw_offer_from = None;
        self.draw_accepted = [false; SEAT_COUNT];
        self.phase = Phase::Finished;
        self.current_turn = None;
        self.outcome = Some(outcome.clone());
        events.push(GameEvent {
            kind: "game_over".into(),
            payload: json!(outcome),
        });
    }

    fn advance_turn_after(&mut self, actor: Seat, events: &mut Vec<GameEvent>) {
        if self.phase != Phase::Playing {
            return;
        }
        let next = 1 - actor;
        if self.all_legal_targets(next).is_empty() {
            self.finish_loss(next, "no_legal_moves", events);
        } else {
            self.current_turn = Some(next);
        }
    }

    fn maybe_start_playing(&mut self, events: &mut Vec<GameEvent>) {
        if self.phase != Phase::Setup {
            return;
        }
        if self.setup_ready.iter().all(|&r| r) {
            self.shuffle_piece_ids();
            self.phase = Phase::Playing;
            if self.all_legal_targets(0).is_empty() {
                self.finish_loss(0, "no_legal_moves", events);
            } else {
                self.current_turn = Some(0);
                events.push(GameEvent {
                    kind: "playing_started".into(),
                    payload: json!({ "first_turn": 0 }),
                });
            }
        }
    }

    fn handle_confirm_setup(
        &mut self,
        seat: Seat,
        auto: bool,
    ) -> Result<Vec<GameEvent>, GameError> {
        if self.phase != Phase::Setup {
            return Err(GameError::InvalidPhase(
                "confirm_setup is only allowed during setup".into(),
            ));
        }
        if self.setup_ready[seat] {
            if auto {
                return Ok(Vec::new());
            }
            return Err(GameError::IllegalMove("setup already confirmed".into()));
        }
        self.setup_ready[seat] = true;
        let mut events = vec![GameEvent {
            kind: "setup_confirmed".into(),
            payload: json!({ "seat": seat, "auto": auto }),
        }];
        self.maybe_start_playing(&mut events);
        Ok(events)
    }

    fn handle_skip_or_timeout(
        &mut self,
        seat: Seat,
        is_timeout: bool,
    ) -> Result<Vec<GameEvent>, GameError> {
        if self.phase != Phase::Playing {
            return Err(GameError::InvalidPhase(
                "skip/timeout is only allowed during playing".into(),
            ));
        }
        if self.current_turn != Some(seat) {
            return Err(GameError::NotYourTurn);
        }

        self.timeouts[seat] = self.timeouts[seat].saturating_add(1);
        self.total_plies += 1;
        self.no_capture_plies += 1;

        let mut events = vec![GameEvent {
            kind: if is_timeout {
                "turn_timeout".into()
            } else {
                "turn_skipped".into()
            },
            payload: json!({ "seat": seat, "timeouts": self.timeouts[seat] }),
        }];

        if self.timeouts[seat] >= MAX_TIMEOUTS {
            let reason = if is_timeout {
                "timeout_limit"
            } else {
                "skip_limit"
            };
            self.finish_loss(seat, reason, &mut events);
        } else if self.no_capture_plies >= AUTO_DRAW_NO_CAPTURE_PLIES {
            self.finish_draw("70_plies_without_capture", &mut events);
        } else {
            self.advance_turn_after(seat, &mut events);
        }

        Ok(events)
    }

    /// Omniscient view strictly for post-game replay recording (never sent during live play).
    pub fn replay_view(&self) -> Junqi2View {
        let mut pieces = Vec::new();
        for (node_id, slot) in self.board.iter().enumerate() {
            let Some(piece) = slot else {
                continue;
            };
            pieces.push(PieceView {
                id: piece.id,
                node_id: node_id as u16,
                seat: piece.seat,
                kind: Some(piece.kind),
                revealed: true,
            });
        }
        Junqi2View {
            stage: self.phase,
            my_seat: None,
            current_turn: self.current_turn,
            setup_ready: self.setup_ready,
            eliminated: self.eliminated,
            timeouts: self.timeouts,
            commander_dead: self.commander_dead,
            pieces,
            legal_targets: Vec::new(),
            last_battle: self.last_battle.clone(),
            no_capture_plies: self.no_capture_plies,
            total_plies: self.total_plies,
            draw_offer_from: self.draw_offer_from,
            draw_accepted: self.draw_accepted,
            phase: self.phase,
            outcome: self.outcome.clone(),
        }
    }
}

impl Game for Junqi2Game {
    type Action = JunqiAction;
    type View = Junqi2View;

    fn apply(&mut self, seat: Seat, action: Self::Action) -> Result<Vec<GameEvent>, GameError> {
        Self::validate_seat(seat)?;
        if self.phase == Phase::Finished {
            return Err(GameError::AlreadyFinished);
        }

        match action {
            JunqiAction::SwapSetup { node_a, node_b } => {
                if self.phase != Phase::Setup {
                    return Err(GameError::InvalidPhase(
                        "swap_setup is only allowed during setup".into(),
                    ));
                }
                if self.setup_ready[seat] {
                    return Err(GameError::IllegalMove("setup already confirmed".into()));
                }
                if self.setup_actions[seat] >= MAX_SETUP_ACTIONS_PER_SEAT {
                    return Err(GameError::IllegalMove("setup adjustment limit reached".into()));
                }
                if node_a == node_b {
                    return Err(GameError::IllegalMove("cannot swap identical nodes".into()));
                }
                let pa = self
                    .board
                    .get(usize::from(node_a))
                    .copied()
                    .flatten()
                    .ok_or_else(|| GameError::IllegalMove("node_a has no piece".into()))?;
                let pb = self
                    .board
                    .get(usize::from(node_b))
                    .copied()
                    .flatten()
                    .ok_or_else(|| GameError::IllegalMove("node_b has no piece".into()))?;
                if pa.seat != seat || pb.seat != seat {
                    return Err(GameError::IllegalMove(
                        "can only swap your own pieces".into(),
                    ));
                }
                validate_setup_placement(seat, node_a, pb.kind)?;
                validate_setup_placement(seat, node_b, pa.kind)?;
                self.board[usize::from(node_a)] = Some(pb);
                self.board[usize::from(node_b)] = Some(pa);
                self.setup_actions[seat] += 1;
                // Do not emit swapped node IDs so opponents cannot infer piece moves.
                Ok(vec![GameEvent {
                    kind: "setup_updated".into(),
                    payload: json!({ "seat": seat }),
                }])
            }
            JunqiAction::LoadPreset { preset } => {
                if self.phase != Phase::Setup {
                    return Err(GameError::InvalidPhase(
                        "load_preset is only allowed during setup".into(),
                    ));
                }
                if self.setup_ready[seat] {
                    return Err(GameError::IllegalMove("setup already confirmed".into()));
                }
                if self.setup_actions[seat] >= MAX_SETUP_ACTIONS_PER_SEAT {
                    return Err(GameError::IllegalMove("setup adjustment limit reached".into()));
                }
                self.apply_preset_unchecked(seat, preset);
                self.setup_actions[seat] += 1;
                // Do not broadcast preset name so opponents cannot deduce formation.
                Ok(vec![GameEvent {
                    kind: "setup_updated".into(),
                    payload: json!({ "seat": seat }),
                }])
            }
            JunqiAction::ConfirmSetup => self.handle_confirm_setup(seat, false),
            JunqiAction::Move { from, to } => {
                if self.phase != Phase::Playing {
                    return Err(GameError::InvalidPhase(
                        "move is only allowed during playing".into(),
                    ));
                }
                if self.current_turn != Some(seat) {
                    return Err(GameError::NotYourTurn);
                }
                if usize::from(from) >= NODE_COUNT || usize::from(to) >= NODE_COUNT {
                    return Err(GameError::IllegalMove("node id out of bounds".into()));
                }
                let legal = self.legal_targets_from(seat, from);
                if !legal.contains(&to) {
                    return Err(GameError::IllegalMove(format!(
                        "illegal move from {from} to {to}"
                    )));
                }
                let attacker = self.board[usize::from(from)]
                    .ok_or_else(|| GameError::IllegalMove("source node empty".into()))?;
                let defender = self.board[usize::from(to)];

                self.total_plies += 1;
                let mut events = Vec::new();

                match defender {
                    None => {
                        self.board[usize::from(from)] = None;
                        self.board[usize::from(to)] = Some(attacker);
                        self.no_capture_plies += 1;
                        events.push(GameEvent {
                            kind: "piece_moved".into(),
                            payload: json!({ "seat": seat, "from": from, "to": to }),
                        });
                    }
                    Some(def) => {
                        self.no_capture_plies = 0;
                        let (outcome, attacker_survives, defender_survives, flag_captured) =
                            resolve_combat(attacker.kind, def.kind);
                        self.board[usize::from(from)] = None;
                        self.board[usize::from(to)] = match (attacker_survives, defender_survives) {
                            (true, false) => Some(attacker),
                            (false, true) => Some(def),
                            (false, false) => None,
                            (true, true) => unreachable!(),
                        };

                        let mut revealed_flag_seats = Vec::new();
                        if !attacker_survives
                            && attacker.kind == PieceKind::Commander
                            && self.reveal_seat_flag(attacker.seat, &mut events)
                        {
                            revealed_flag_seats.push(attacker.seat);
                        }
                        if !defender_survives
                            && def.kind == PieceKind::Commander
                            && self.reveal_seat_flag(def.seat, &mut events)
                        {
                            revealed_flag_seats.push(def.seat);
                        }

                        let summary = BattleSummary {
                            ply: self.total_plies,
                            from,
                            to,
                            attacker_seat: attacker.seat,
                            defender_seat: def.seat,
                            outcome,
                            flag_captured,
                            revealed_flag_seats: revealed_flag_seats.clone(),
                        };
                        self.last_battle = Some(summary.clone());
                        events.push(GameEvent {
                            kind: "battle".into(),
                            payload: json!(summary),
                        });

                        if flag_captured {
                            self.finish_loss(def.seat, "flag_captured", &mut events);
                        }
                    }
                }

                if self.phase == Phase::Playing {
                    if self.no_capture_plies >= AUTO_DRAW_NO_CAPTURE_PLIES {
                        self.finish_draw("70_plies_without_capture", &mut events);
                    } else {
                        self.advance_turn_after(seat, &mut events);
                    }
                }
                Ok(events)
            }
            JunqiAction::Skip => self.handle_skip_or_timeout(seat, false),
            JunqiAction::Surrender => {
                if self.phase != Phase::Playing {
                    return Err(GameError::InvalidPhase(
                        "surrender is only allowed during playing".into(),
                    ));
                }
                let mut events = Vec::new();
                self.finish_loss(seat, "resign", &mut events);
                Ok(events)
            }
            JunqiAction::OfferDraw => {
                if self.phase != Phase::Playing {
                    return Err(GameError::InvalidPhase(
                        "draw offer is only allowed during playing".into(),
                    ));
                }
                if self.draw_offer_from.is_some() {
                    return Err(GameError::IllegalMove("draw offer already pending".into()));
                }
                if self.draw_offers_made[seat] >= MAX_DRAW_OFFERS_PER_SEAT {
                    return Err(GameError::IllegalMove("draw offer limit reached".into()));
                }
                self.draw_offers_made[seat] += 1;
                self.draw_offer_from = Some(seat);
                self.draw_accepted = [false; SEAT_COUNT];
                self.draw_accepted[seat] = true;
                Ok(vec![GameEvent {
                    kind: "draw_offered".into(),
                    payload: json!({ "seat": seat }),
                }])
            }
            JunqiAction::RespondDraw { accept } => {
                if self.phase != Phase::Playing {
                    return Err(GameError::InvalidPhase(
                        "draw response is only allowed during playing".into(),
                    ));
                }
                if self.draw_offer_from.is_none() || self.draw_accepted[seat] {
                    return Err(GameError::IllegalMove(
                        "no pending draw offer for seat".into(),
                    ));
                }
                let mut events = Vec::new();
                if !accept {
                    self.draw_offer_from = None;
                    self.draw_accepted = [false; SEAT_COUNT];
                    events.push(GameEvent {
                        kind: "draw_declined".into(),
                        payload: json!({ "seat": seat }),
                    });
                } else {
                    self.draw_accepted[seat] = true;
                    events.push(GameEvent {
                        kind: "draw_accepted".into(),
                        payload: json!({ "seat": seat }),
                    });
                    if self.draw_accepted.iter().all(|&a| a) {
                        self.finish_draw("draw_agreed", &mut events);
                    }
                }
                Ok(events)
            }
        }
    }

    fn on_timeout(&mut self, seat: Seat) -> Result<Vec<GameEvent>, GameError> {
        Self::validate_seat(seat)?;
        if self.phase == Phase::Finished {
            return Ok(Vec::new());
        }
        if self.phase == Phase::Setup {
            return self.handle_confirm_setup(seat, true);
        }
        self.handle_skip_or_timeout(seat, true)
    }

    fn on_disconnect_timeout(&mut self, seat: Seat) -> Result<Vec<GameEvent>, GameError> {
        Self::validate_seat(seat)?;
        if self.phase == Phase::Finished {
            return Ok(Vec::new());
        }
        let mut events = Vec::new();
        self.finish_loss(seat, "disconnect_timeout", &mut events);
        Ok(events)
    }

    fn view(&self, viewer: Viewer) -> Self::View {
        let my_seat = match viewer {
            Viewer::Player { seat } if seat < SEAT_COUNT => Some(seat),
            _ => None,
        };
        let mut pieces = Vec::new();
        for (node_id, slot) in self.board.iter().enumerate() {
            let Some(piece) = slot else {
                continue;
            };
            let visible =
                self.phase == Phase::Finished || piece.revealed || my_seat == Some(piece.seat);
            let public_id = if self.phase == Phase::Setup && !visible {
                // Mask real setup piece IDs so opponents cannot track setup swaps.
                1000 + node_id as u16
            } else {
                piece.id
            };
            pieces.push(PieceView {
                id: public_id,
                node_id: node_id as u16,
                seat: piece.seat,
                kind: visible.then_some(piece.kind),
                revealed: piece.revealed,
            });
        }
        let legal_targets = match (self.phase, my_seat, self.current_turn) {
            (Phase::Playing, Some(seat), Some(turn)) if seat == turn => {
                self.all_legal_targets(seat)
            }
            _ => Vec::new(),
        };
        Junqi2View {
            stage: self.phase,
            my_seat,
            current_turn: self.current_turn,
            setup_ready: self.setup_ready,
            eliminated: self.eliminated,
            timeouts: self.timeouts,
            commander_dead: self.commander_dead,
            pieces,
            legal_targets,
            last_battle: self.last_battle.clone(),
            no_capture_plies: self.no_capture_plies,
            total_plies: self.total_plies,
            draw_offer_from: self.draw_offer_from,
            draw_accepted: self.draw_accepted,
            phase: self.phase,
            outcome: self.outcome.clone(),
        }
    }

    fn phase(&self) -> Phase {
        self.phase
    }

    fn current_turn(&self) -> Option<Seat> {
        if self.phase == Phase::Playing {
            self.current_turn
        } else {
            None
        }
    }

    fn active_timer_seats(&self) -> Vec<Seat> {
        match self.phase {
            Phase::Setup => (0..SEAT_COUNT)
                .filter(|&s| !self.setup_ready[s])
                .collect(),
            Phase::Playing => self.current_turn.into_iter().collect(),
            Phase::Finished => Vec::new(),
        }
    }

    fn is_seat_eliminated(&self, seat: Seat) -> bool {
        self.eliminated.get(seat).copied().unwrap_or(false)
    }

    fn outcome(&self) -> Option<GameOutcome> {
        self.outcome.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn board_mountain_barriers_block_cols_1_and_3_while_bridges_open_0_2_4() {
        let g = board_graph();
        // Bridges exist at cols 0, 2, 4
        assert!(g.road_neighbors[usize::from(half_node(0, 0, 0))].contains(&half_node(1, 0, 4)));
        assert!(g.road_neighbors[usize::from(half_node(0, 0, 2))].contains(&half_node(1, 0, 2)));
        assert!(g.road_neighbors[usize::from(half_node(0, 0, 4))].contains(&half_node(1, 0, 0)));
        // Mountain barriers block cols 1 and 3 across the border
        assert!(!g.road_neighbors[usize::from(half_node(0, 0, 1))].contains(&half_node(1, 0, 3)));
        assert!(!g.road_neighbors[usize::from(half_node(0, 0, 3))].contains(&half_node(1, 0, 1)));
    }

    #[test]
    fn hidden_info_isolation_and_stable_piece_id_across_move() {
        let mut game = Junqi2Game::new();
        game.apply(0, JunqiAction::ConfirmSetup).unwrap();
        game.apply(1, JunqiAction::ConfirmSetup).unwrap();
        assert_eq!(game.phase(), Phase::Playing);

        let v0 = game.view(Viewer::Player { seat: 0 });
        let v1 = game.view(Viewer::Player { seat: 1 });
        let vs = game.view(Viewer::Spectator);

        // Seat 0 sees own 25 pieces, opponent's 25 pieces have kind = None
        assert_eq!(v0.pieces.iter().filter(|p| p.seat == 0 && p.kind.is_some()).count(), 25);
        assert_eq!(v0.pieces.iter().filter(|p| p.seat == 1 && p.kind.is_none()).count(), 25);
        // Seat 1 sees own 25 pieces, opponent's 25 pieces have kind = None
        assert_eq!(v1.pieces.iter().filter(|p| p.seat == 1 && p.kind.is_some()).count(), 25);
        assert_eq!(v1.pieces.iter().filter(|p| p.seat == 0 && p.kind.is_none()).count(), 25);
        // Spectator sees all 50 pieces with kind = None
        assert_eq!(vs.pieces.iter().filter(|p| p.kind.is_none()).count(), 50);

        // Pick a legal non-capturing move for Seat 0 and verify its opaque `id` moves with the piece!
        let first_legal = v0
            .legal_targets
            .iter()
            .find_map(|lt| {
                lt.targets
                    .iter()
                    .find(|&&t| !v0.pieces.iter().any(|p| p.node_id == t))
                    .map(|&t| (lt.from, t))
            })
            .expect("empty legal target");
        let piece_id_before = v0
            .pieces
            .iter()
            .find(|p| p.node_id == first_legal.0)
            .unwrap()
            .id;

        game.apply(
            0,
            JunqiAction::Move {
                from: first_legal.0,
                to: first_legal.1,
            },
        )
        .unwrap();

        let v1_after = game.view(Viewer::Player { seat: 1 });
        let moved_piece = v1_after
            .pieces
            .iter()
            .find(|p| p.node_id == first_legal.1)
            .unwrap();
        assert_eq!(moved_piece.id, piece_id_before);
        assert!(moved_piece.kind.is_none(), "moved piece must stay hidden");
    }

    #[test]
    fn commander_death_reveals_flag_and_flag_capture_wins() {
        let mut game = Junqi2Game::new();
        game.board = [None; NODE_COUNT];
        game.phase = Phase::Playing;
        game.current_turn = Some(0);
        game.setup_ready = [true; SEAT_COUNT];
        game.board[usize::from(half_node(0, 5, 1))] = Some(Piece {
            id: 1,
            seat: 0,
            kind: PieceKind::Flag,
            revealed: false,
        });
        game.board[usize::from(half_node(0, 0, 0))] = Some(Piece {
            id: 2,
            seat: 0,
            kind: PieceKind::Commander,
            revealed: false,
        });
        game.board[usize::from(half_node(1, 5, 1))] = Some(Piece {
            id: 33,
            seat: 1,
            kind: PieceKind::Flag,
            revealed: false,
        });
        game.board[usize::from(half_node(1, 0, 4))] = Some(Piece {
            id: 34,
            seat: 1,
            kind: PieceKind::Commander,
            revealed: false,
        });
        game.board[usize::from(half_node(0, 1, 0))] = Some(Piece {
            id: 3,
            seat: 0,
            kind: PieceKind::Division,
            revealed: false,
        });
        game.board[usize::from(half_node(1, 1, 4))] = Some(Piece {
            id: 35,
            seat: 1,
            kind: PieceKind::Division,
            revealed: false,
        });

        // Commanders clash across left bridge -> mutual destruction -> both flags revealed!
        game.apply(
            0,
            JunqiAction::Move {
                from: half_node(0, 0, 0),
                to: half_node(1, 0, 4),
            },
        )
        .unwrap();
        assert_eq!(game.commander_dead, [true, true]);
        let spec = game.view(Viewer::Spectator);
        assert_eq!(
            spec.pieces
                .iter()
                .filter(|p| p.kind == Some(PieceKind::Flag) && p.revealed)
                .count(),
            2
        );
    }

    #[test]
    fn finish_clears_pending_draw_offer() {
        let mut game = Junqi2Game::new();
        game.apply(0, JunqiAction::ConfirmSetup).unwrap();
        game.apply(1, JunqiAction::ConfirmSetup).unwrap();
        game.apply(0, JunqiAction::OfferDraw).unwrap();
        assert_eq!(game.draw_offer_from, Some(0));

        game.apply(1, JunqiAction::Surrender).unwrap();
        assert_eq!(game.phase(), Phase::Finished);
        assert_eq!(game.draw_offer_from, None);
        assert_eq!(game.draw_accepted, [false; SEAT_COUNT]);
    }
}
