use std::collections::VecDeque;
use std::sync::OnceLock;

use rand::seq::SliceRandom;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::games::{Game, GameError, GameEvent, GameOutcome, Phase, Seat, Viewer};

pub const NODE_COUNT: usize = 129;
pub const SEAT_COUNT: usize = 4;
pub const QUADRANT_SIZE: usize = 30;
pub const PALACE_START: usize = 120;
pub const MAX_TIMEOUTS: u8 = 5;
pub const SURRENDER_MIN_PLIES: u32 = 20;
pub const AUTO_DRAW_NO_CAPTURE_PLIES: u32 = 70;
const MAX_SETUP_ACTIONS_PER_SEAT: u16 = 300;
const MAX_DRAW_OFFERS_PER_SEAT: u8 = 10;

const CAMP_COORDS: [(usize, usize); 5] = [(1, 1), (1, 3), (2, 2), (3, 1), (3, 3)];
const HQ_COORDS: [(usize, usize); 2] = [(5, 1), (5, 3)];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NodeKind {
    Post,
    Camp,
    Hq,
    Palace,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PieceKind {
    Flag,
    Mine,
    Bomb,
    Commander,
    Corps,
    Division,
    Brigade,
    Regiment,
    Battalion,
    Company,
    Platoon,
    Engineer,
}

impl PieceKind {
    pub const fn rank(self) -> Option<u8> {
        match self {
            Self::Commander => Some(9),
            Self::Corps => Some(8),
            Self::Division => Some(7),
            Self::Brigade => Some(6),
            Self::Regiment => Some(5),
            Self::Battalion => Some(4),
            Self::Company => Some(3),
            Self::Platoon => Some(2),
            Self::Engineer => Some(1),
            Self::Flag | Self::Mine | Self::Bomb => None,
        }
    }

    pub const fn is_inherently_immobile(self) -> bool {
        matches!(self, Self::Flag | Self::Mine)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Preset {
    Standard,
    Defensive,
    Aggressive,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Piece {
    id: u16,
    seat: Seat,
    kind: PieceKind,
    revealed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BattleOutcome {
    AttackerWins,
    DefenderWins,
    MutualDestruction,
    FlagCaptured,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BattleSummary {
    pub ply: u32,
    pub from: u16,
    pub to: u16,
    pub attacker_seat: Seat,
    pub defender_seat: Seat,
    pub outcome: BattleOutcome,
    pub flag_captured: bool,
    pub revealed_flag_seats: Vec<Seat>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PieceView {
    pub id: u16,
    pub node_id: u16,
    pub seat: Seat,
    pub kind: Option<PieceKind>,
    pub revealed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LegalTargets {
    pub from: u16,
    pub targets: Vec<u16>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum JunqiAction {
    SwapSetup { node_a: u16, node_b: u16 },
    LoadPreset { preset: Preset },
    ConfirmSetup,
    Move { from: u16, to: u16 },
    Skip,
    Surrender,
    OfferDraw,
    RespondDraw { accept: bool },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JunqiView {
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

/// Static, immutable 129-node board topology for Tencent QQ Four-Player Junqi.
#[derive(Debug)]
struct BoardGraph {
    node_kinds: [NodeKind; NODE_COUNT],
    road_neighbors: Vec<Vec<u16>>,
    rail_neighbors: Vec<Vec<u16>>,
    rail_lines: Vec<Vec<u16>>,
    /// For each node, `(line_index, position_in_line)` for every rail line passing through it.
    node_rail_lines: Vec<Vec<(usize, usize)>>,
    is_rail: [bool; NODE_COUNT],
}

pub const fn quadrant_node(seat: Seat, row: usize, col: usize) -> u16 {
    (seat * QUADRANT_SIZE + row * 5 + col) as u16
}

pub const fn palace_node(pr: usize, pc: usize) -> u16 {
    (PALACE_START + pr * 3 + pc) as u16
}

pub fn decode_quadrant_node(node: u16) -> Option<(Seat, usize, usize)> {
    let idx = usize::from(node);
    if idx >= PALACE_START {
        return None;
    }
    let seat = idx / QUADRANT_SIZE;
    let rem = idx % QUADRANT_SIZE;
    let row = rem / 5;
    let col = rem % 5;
    Some((seat, row, col))
}

const fn is_same_team(a: Seat, b: Seat) -> bool {
    a % 2 == b % 2
}

fn board_graph() -> &'static BoardGraph {
    static GRAPH: OnceLock<BoardGraph> = OnceLock::new();
    GRAPH.get_or_init(BoardGraph::build)
}

impl BoardGraph {
    fn build() -> Self {
        let mut node_kinds = [NodeKind::Post; NODE_COUNT];
        for seat in 0..SEAT_COUNT {
            for &(r, c) in &CAMP_COORDS {
                node_kinds[usize::from(quadrant_node(seat, r, c))] = NodeKind::Camp;
            }
            for &(r, c) in &HQ_COORDS {
                node_kinds[usize::from(quadrant_node(seat, r, c))] = NodeKind::Hq;
            }
        }
        for kind in node_kinds.iter_mut().skip(PALACE_START) {
            *kind = NodeKind::Palace;
        }

        let mut road_neighbors = vec![Vec::new(); NODE_COUNT];
        let add_road = |adj: &mut [Vec<u16>], a: u16, b: u16| {
            adj[usize::from(a)].push(b);
            adj[usize::from(b)].push(a);
        };

        for seat in 0..SEAT_COUNT {
            // Orthogonal 4-way edges within quadrant.
            for r in 0..6 {
                for c in 0..5 {
                    let a = quadrant_node(seat, r, c);
                    if c + 1 < 5 {
                        add_road(&mut road_neighbors, a, quadrant_node(seat, r, c + 1));
                    }
                    if r + 1 < 6 {
                        add_road(&mut road_neighbors, a, quadrant_node(seat, r + 1, c));
                    }
                }
            }
            // Camp diagonal edges (orthogonal ones are already added above, giving 8-adjacency).
            for &(cr, cc) in &CAMP_COORDS {
                let camp = quadrant_node(seat, cr, cc);
                for (dr, dc) in [(-1isize, -1isize), (-1, 1), (1, -1), (1, 1)] {
                    let nr = (cr as isize + dr) as usize;
                    let nc = (cc as isize + dc) as usize;
                    add_road(&mut road_neighbors, camp, quadrant_node(seat, nr, nc));
                }
            }
        }

        for list in &mut road_neighbors {
            list.sort_unstable();
            list.dedup();
        }

        // Predefined continuous railway lines for non-engineer straight/curved sliding.
        // Every undirected railway edge is a consecutive pair in at least one rail line.
        let mut rail_lines: Vec<Vec<u16>> = Vec::with_capacity(18);

        // 1) 8 quadrant horizontal railways: Row 0 (frontline) and Row 4 (back rail) per seat.
        for seat in 0..SEAT_COUNT {
            rail_lines.push((0..5).map(|c| quadrant_node(seat, 0, c)).collect());
            rail_lines.push((0..5).map(|c| quadrant_node(seat, 4, c)).collect());
        }

        // 2) 3 North-South straight lines through the 3x3 Palace:
        //    - West col: South col 0 <-> Palace col 0 (126,123,120) <-> North col 4
        rail_lines.push(vec![
            quadrant_node(0, 4, 0),
            quadrant_node(0, 3, 0),
            quadrant_node(0, 2, 0),
            quadrant_node(0, 1, 0),
            quadrant_node(0, 0, 0),
            palace_node(2, 0), // 126
            palace_node(1, 0), // 123
            palace_node(0, 0), // 120
            quadrant_node(2, 0, 4),
            quadrant_node(2, 1, 4),
            quadrant_node(2, 2, 4),
            quadrant_node(2, 3, 4),
            quadrant_node(2, 4, 4),
        ]);
        //    - Center col: South (0,2) <-> Palace col 1 (127,124,121) <-> North (0,2)
        rail_lines.push(vec![
            quadrant_node(0, 0, 2),
            palace_node(2, 1), // 127
            palace_node(1, 1), // 124
            palace_node(0, 1), // 121
            quadrant_node(2, 0, 2),
        ]);
        //    - East col: South col 4 <-> Palace col 2 (128,125,122) <-> North col 0
        rail_lines.push(vec![
            quadrant_node(0, 4, 4),
            quadrant_node(0, 3, 4),
            quadrant_node(0, 2, 4),
            quadrant_node(0, 1, 4),
            quadrant_node(0, 0, 4),
            palace_node(2, 2), // 128
            palace_node(1, 2), // 125
            palace_node(0, 2), // 122
            quadrant_node(2, 0, 0),
            quadrant_node(2, 1, 0),
            quadrant_node(2, 2, 0),
            quadrant_node(2, 3, 0),
            quadrant_node(2, 4, 0),
        ]);

        // 3) 3 West-East straight lines through the 3x3 Palace:
        //    - North row: West col 0 <-> Palace row 0 (120,121,122) <-> East col 4
        rail_lines.push(vec![
            quadrant_node(3, 4, 0),
            quadrant_node(3, 3, 0),
            quadrant_node(3, 2, 0),
            quadrant_node(3, 1, 0),
            quadrant_node(3, 0, 0),
            palace_node(0, 0), // 120
            palace_node(0, 1), // 121
            palace_node(0, 2), // 122
            quadrant_node(1, 0, 4),
            quadrant_node(1, 1, 4),
            quadrant_node(1, 2, 4),
            quadrant_node(1, 3, 4),
            quadrant_node(1, 4, 4),
        ]);
        //    - Center row: West (0,2) <-> Palace row 1 (123,124,125) <-> East (0,2)
        rail_lines.push(vec![
            quadrant_node(3, 0, 2),
            palace_node(1, 0), // 123
            palace_node(1, 1), // 124
            palace_node(1, 2), // 125
            quadrant_node(1, 0, 2),
        ]);
        //    - South row: West col 4 <-> Palace row 2 (126,127,128) <-> East col 0
        rail_lines.push(vec![
            quadrant_node(3, 4, 4),
            quadrant_node(3, 3, 4),
            quadrant_node(3, 2, 4),
            quadrant_node(3, 1, 4),
            quadrant_node(3, 0, 4),
            palace_node(2, 0), // 126
            palace_node(2, 1), // 127
            palace_node(2, 2), // 128
            quadrant_node(1, 0, 0),
            quadrant_node(1, 1, 0),
            quadrant_node(1, 2, 0),
            quadrant_node(1, 3, 0),
            quadrant_node(1, 4, 0),
        ]);

        // 4) 4 outer corner curved arcs (SE, NE, NW, SW):
        //    seat col 4 (4,4..0,4) <-> curved rail <-> next_seat col 0 (0,0..4,0).
        for seat in 0..SEAT_COUNT {
            let next_seat = (seat + 1) % SEAT_COUNT;
            rail_lines.push(vec![
                quadrant_node(seat, 4, 4),
                quadrant_node(seat, 3, 4),
                quadrant_node(seat, 2, 4),
                quadrant_node(seat, 1, 4),
                quadrant_node(seat, 0, 4),
                quadrant_node(next_seat, 0, 0),
                quadrant_node(next_seat, 1, 0),
                quadrant_node(next_seat, 2, 0),
                quadrant_node(next_seat, 3, 0),
                quadrant_node(next_seat, 4, 0),
            ]);
        }

        let mut rail_neighbors = vec![Vec::new(); NODE_COUNT];
        let mut node_rail_lines = vec![Vec::new(); NODE_COUNT];
        let mut is_rail = [false; NODE_COUNT];

        for (line_idx, line) in rail_lines.iter().enumerate() {
            for (pos, &node) in line.iter().enumerate() {
                let n = usize::from(node);
                is_rail[n] = true;
                node_rail_lines[n].push((line_idx, pos));
            }
            for pair in line.windows(2) {
                let a = pair[0];
                let b = pair[1];
                rail_neighbors[usize::from(a)].push(b);
                rail_neighbors[usize::from(b)].push(a);
            }
        }

        for list in &mut rail_neighbors {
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

/// 25 non-camp slots in a quadrant, ordered row-by-row from (0,0) to (5,4).
pub(crate) const SETUP_SLOTS: [(usize, usize); 25] = [
    (0, 0), (0, 1), (0, 2), (0, 3), (0, 4),
    (1, 0),         (1, 2),         (1, 4),
    (2, 0), (2, 1),         (2, 3), (2, 4),
    (3, 0),         (3, 2),         (3, 4),
    (4, 0), (4, 1), (4, 2), (4, 3), (4, 4),
    (5, 0), (5, 1), (5, 2), (5, 3), (5, 4),
];

pub(crate) fn preset_layout(preset: Preset) -> [PieceKind; 25] {
    use PieceKind::*;
    match preset {
        Preset::Standard => [
            // Row 0 (no bomb, no mine, no flag)
            Brigade, Company, Division, Company, Brigade,
            // Row 1 (1,0), (1,2), (1,4)
            Bomb, Regiment, Bomb,
            // Row 2 (2,0), (2,1), (2,3), (2,4)
            Commander, Battalion, Battalion, Corps,
            // Row 3 (3,0), (3,2), (3,4)
            Division, Engineer, Regiment,
            // Row 4 (mines allowed)
            Engineer, Mine, Platoon, Mine, Engineer,
            // Row 5 (HQ at (5,1)=Flag, (5,3)=Platoon)
            Platoon, Flag, Mine, Platoon, Company,
        ],
        Preset::Defensive => [
            // Row 0
            Company, Platoon, Regiment, Platoon, Company,
            // Row 1
            Division, Brigade, Division,
            // Row 2
            Bomb, Battalion, Battalion, Bomb,
            // Row 3
            Corps, Commander, Brigade,
            // Row 4
            Engineer, Regiment, Mine, Mine, Engineer,
            // Row 5 (HQ at (5,3)=Flag surrounded by mines)
            Engineer, Platoon, Company, Flag, Mine,
        ],
        Preset::Aggressive => [
            // Row 0
            Commander, Engineer, Division, Engineer, Corps,
            // Row 1
            Bomb, Division, Bomb,
            // Row 2
            Brigade, Regiment, Regiment, Brigade,
            // Row 3
            Battalion, Engineer, Battalion,
            // Row 4
            Company, Mine, Company, Mine, Company,
            // Row 5 (HQ at (5,1)=Flag)
            Mine, Flag, Platoon, Platoon, Platoon,
        ],
    }
}

fn validate_setup_placement(seat: Seat, node: u16, kind: PieceKind) -> Result<(), GameError> {
    let Some((node_seat, row, col)) = decode_quadrant_node(node) else {
        return Err(GameError::IllegalMove(
            "setup node must be inside your quadrant".into(),
        ));
    };
    if node_seat != seat {
        return Err(GameError::IllegalMove(
            "setup node belongs to another seat".into(),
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
pub struct JunqiGame {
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

impl Default for JunqiGame {
    fn default() -> Self {
        Self::new()
    }
}

impl JunqiGame {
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
        let start = seat * QUADRANT_SIZE;
        for slot in &mut self.board[start..start + QUADRANT_SIZE] {
            *slot = None;
        }
        let layout = preset_layout(preset);
        for (idx, (&(r, c), &kind)) in SETUP_SLOTS.iter().zip(layout.iter()).enumerate() {
            let node = quadrant_node(seat, r, c);
            self.board[usize::from(node)] = Some(Piece {
                id: (seat * 32 + idx + 1) as u16,
                seat,
                kind,
                revealed: false,
            });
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

        // 1) Road moves (1 step, including camp 8-adjacency).
        for &next in &graph.road_neighbors[from_idx] {
            if self.can_enter_node(seat, next) {
                targets.push(next);
            }
        }

        // 2) Railway moves (if standing on a railway node).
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
                                if !is_same_team(seat, occ.seat)
                                    && graph.node_kinds[next_idx] != NodeKind::Camp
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
                    // Slide backward along rail line.
                    for &next in line[..pos].iter().rev() {
                        if !self.try_push_rail_step(seat, next, &mut targets) {
                            break;
                        }
                    }
                    // Slide forward along rail line.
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

    fn can_enter_node(&self, seat: Seat, target: u16) -> bool {
        let idx = usize::from(target);
        match self.board[idx] {
            None => true,
            Some(occ) => {
                !is_same_team(seat, occ.seat) && board_graph().node_kinds[idx] != NodeKind::Camp
            }
        }
    }

    /// Returns `true` if sliding can continue past `next` (i.e., `next` was empty).
    fn try_push_rail_step(&self, seat: Seat, next: u16, targets: &mut Vec<u16>) -> bool {
        let idx = usize::from(next);
        match self.board[idx] {
            None => {
                targets.push(next);
                true
            }
            Some(occ) => {
                if !is_same_team(seat, occ.seat) && board_graph().node_kinds[idx] != NodeKind::Camp
                {
                    targets.push(next);
                }
                false
            }
        }
    }

    fn all_legal_targets(&self, seat: Seat) -> Vec<LegalTargets> {
        let mut groups = Vec::new();
        for node_id in 0..NODE_COUNT {
            let Some(piece) = self.board[node_id] else {
                continue;
            };
            if piece.seat != seat {
                continue;
            }
            let targets = self.legal_targets_from(seat, node_id as u16);
            if !targets.is_empty() {
                groups.push(LegalTargets {
                    from: node_id as u16,
                    targets,
                });
            }
        }
        groups
    }

    fn seat_has_any_legal_move(&self, seat: Seat) -> bool {
        for node_id in 0..NODE_COUNT {
            let Some(piece) = self.board[node_id] else {
                continue;
            };
            if piece.seat != seat {
                continue;
            }
            if !self.legal_targets_from(seat, node_id as u16).is_empty() {
                return true;
            }
        }
        false
    }

    fn reveal_seat_flag(&mut self, seat: Seat, events: &mut Vec<GameEvent>) -> bool {
        if self.commander_dead[seat] {
            return false;
        }
        self.commander_dead[seat] = true;
        let mut revealed_node = None;
        for (idx, slot) in self.board.iter_mut().enumerate() {
            if let Some(piece) = slot
                && piece.seat == seat
                && piece.kind == PieceKind::Flag
            {
                piece.revealed = true;
                revealed_node = Some(idx as u16);
                break;
            }
        }
        events.push(GameEvent {
            kind: "flag_revealed".into(),
            payload: json!({
                "seat": seat,
                "node_id": revealed_node,
            }),
        });
        true
    }

    fn eliminate_seat(&mut self, seat: Seat, reason: &str, events: &mut Vec<GameEvent>) {
        if self.eliminated[seat] {
            return;
        }
        self.eliminated[seat] = true;
        for slot in &mut self.board {
            if matches!(slot, Some(p) if p.seat == seat) {
                *slot = None;
            }
        }
        if self.draw_offer_from == Some(seat) {
            self.draw_offer_from = None;
            self.draw_accepted = [false; SEAT_COUNT];
        } else {
            self.draw_accepted[seat] = false;
        }
        events.push(GameEvent {
            kind: "seat_eliminated".into(),
            payload: json!({
                "seat": seat,
                "reason": reason,
            }),
        });
        if !self.check_team_victory(events) {
            self.check_draw_unanimity(events);
        }
    }

    fn check_team_victory(&mut self, events: &mut Vec<GameEvent>) -> bool {
        if self.phase == Phase::Finished {
            return true;
        }
        let team0_dead = self.eliminated[0] && self.eliminated[2];
        let team1_dead = self.eliminated[1] && self.eliminated[3];
        if team0_dead && team1_dead {
            self.finish_game(
                GameOutcome {
                    winners: vec![],
                    is_draw: true,
                    voided: false,
                    reason: "both_teams_eliminated".into(),
                    scores: None,
                },
                events,
            );
            return true;
        }
        if team0_dead {
            self.finish_game(
                GameOutcome {
                    winners: vec![1, 3],
                    is_draw: false,
                    voided: false,
                    reason: "team_eliminated".into(),
                    scores: None,
                },
                events,
            );
            return true;
        }
        if team1_dead {
            self.finish_game(
                GameOutcome {
                    winners: vec![0, 2],
                    is_draw: false,
                    voided: false,
                    reason: "team_eliminated".into(),
                    scores: None,
                },
                events,
            );
            return true;
        }
        false
    }

    fn finish_game(&mut self, outcome: GameOutcome, events: &mut Vec<GameEvent>) {
        self.phase = Phase::Finished;
        self.current_turn = None;
        self.draw_offer_from = None;
        self.draw_accepted = [false; SEAT_COUNT];
        events.push(GameEvent {
            kind: "game_finished".into(),
            payload: json!({
                "winners": outcome.winners,
                "is_draw": outcome.is_draw,
                "reason": outcome.reason,
            }),
        });
        self.outcome = Some(outcome);
    }

    fn check_auto_draw(&mut self, events: &mut Vec<GameEvent>) -> bool {
        if self.phase == Phase::Finished {
            return true;
        }
        if self.no_capture_plies >= AUTO_DRAW_NO_CAPTURE_PLIES {
            self.finish_game(
                GameOutcome {
                    winners: vec![],
                    is_draw: true,
                    voided: false,
                    reason: "70_plies_without_capture".into(),
                    scores: None,
                },
                events,
            );
            return true;
        }
        false
    }

    fn check_draw_unanimity(&mut self, events: &mut Vec<GameEvent>) -> bool {
        if self.phase == Phase::Finished || self.draw_offer_from.is_none() {
            return false;
        }
        let all_alive_accepted = (0..SEAT_COUNT)
            .filter(|&s| !self.eliminated[s])
            .all(|s| self.draw_accepted[s]);
        if all_alive_accepted {
            self.finish_game(
                GameOutcome {
                    winners: vec![],
                    is_draw: true,
                    voided: false,
                    reason: "draw_agreed".into(),
                    scores: None,
                },
                events,
            );
            return true;
        }
        false
    }

    /// Advances `current_turn` counter-clockwise starting after `from_seat`.
    /// Automatically eliminates any seat whose turn arrives with no legal moves.
    fn advance_turn_after(&mut self, from_seat: Seat, events: &mut Vec<GameEvent>) {
        self.select_next_playable_seat((from_seat + 1) % SEAT_COUNT, events);
    }

    fn select_next_playable_seat(&mut self, start_seat: Seat, events: &mut Vec<GameEvent>) {
        if self.phase == Phase::Finished {
            return;
        }
        let mut candidate = start_seat % SEAT_COUNT;
        for _ in 0..SEAT_COUNT {
            if self.phase == Phase::Finished {
                return;
            }
            if self.eliminated[candidate] {
                candidate = (candidate + 1) % SEAT_COUNT;
                continue;
            }
            if !self.seat_has_any_legal_move(candidate) {
                self.eliminate_seat(candidate, "no_legal_moves", events);
                if self.phase == Phase::Finished {
                    return;
                }
                candidate = (candidate + 1) % SEAT_COUNT;
                continue;
            }
            self.current_turn = Some(candidate);
            return;
        }
        // Fallback if somehow all seats were eliminated without finishing.
        self.check_team_victory(events);
    }

    fn maybe_start_playing(&mut self, events: &mut Vec<GameEvent>) {
        if self.phase != Phase::Setup {
            return;
        }
        if self.setup_ready.iter().all(|&ready| ready) {
            self.shuffle_piece_ids();
            self.phase = Phase::Playing;
            self.select_next_playable_seat(0, events);
            if self.phase == Phase::Playing {
                events.push(GameEvent {
                    kind: "playing_started".into(),
                    payload: json!({
                        "first_turn": self.current_turn,
                    }),
                });
            }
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

    fn handle_swap_setup(
        &mut self,
        seat: Seat,
        node_a: u16,
        node_b: u16,
    ) -> Result<Vec<GameEvent>, GameError> {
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
            return Err(GameError::IllegalMove(
                "cannot swap a node with itself".into(),
            ));
        }
        let Some(Some(piece_a)) = self.board.get(usize::from(node_a)).copied() else {
            return Err(GameError::IllegalMove("node_a has no piece".into()));
        };
        let Some(Some(piece_b)) = self.board.get(usize::from(node_b)).copied() else {
            return Err(GameError::IllegalMove("node_b has no piece".into()));
        };
        if piece_a.seat != seat || piece_b.seat != seat {
            return Err(GameError::IllegalMove(
                "can only swap your own pieces".into(),
            ));
        }
        validate_setup_placement(seat, node_b, piece_a.kind)?;
        validate_setup_placement(seat, node_a, piece_b.kind)?;

        self.board.swap(usize::from(node_a), usize::from(node_b));
        self.setup_actions[seat] += 1;

        // Do not emit swapped node IDs in broadcast events so opponents cannot infer flag moves.
        Ok(vec![GameEvent {
            kind: "setup_updated".into(),
            payload: json!({ "seat": seat }),
        }])
    }

    fn handle_load_preset(
        &mut self,
        seat: Seat,
        preset: Preset,
    ) -> Result<Vec<GameEvent>, GameError> {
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

    fn handle_confirm_setup(&mut self, seat: Seat, auto: bool) -> Result<Vec<GameEvent>, GameError> {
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
            payload: json!({
                "seat": seat,
                "auto": auto,
            }),
        }];
        self.maybe_start_playing(&mut events);
        Ok(events)
    }

    fn handle_move(&mut self, seat: Seat, from: u16, to: u16) -> Result<Vec<GameEvent>, GameError> {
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

        let Some(attacker) = self.board[usize::from(from)] else {
            return Err(GameError::IllegalMove("source node is empty".into()));
        };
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
                    payload: json!({
                        "seat": seat,
                        "from": from,
                        "to": to,
                    }),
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
                    (true, true) => unreachable!("combat cannot leave both pieces alive"),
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

                // Never include unrevealed piece kinds in battle events.
                events.push(GameEvent {
                    kind: "battle".into(),
                    payload: json!({
                        "ply": summary.ply,
                        "from": summary.from,
                        "to": summary.to,
                        "attacker_seat": summary.attacker_seat,
                        "defender_seat": summary.defender_seat,
                        "outcome": summary.outcome,
                        "flag_captured": summary.flag_captured,
                        "revealed_flag_seats": summary.revealed_flag_seats,
                    }),
                });

                if flag_captured {
                    self.eliminate_seat(def.seat, "flag_captured", &mut events);
                }
            }
        }

        if !self.check_auto_draw(&mut events) && self.phase == Phase::Playing {
            self.advance_turn_after(seat, &mut events);
        }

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
            payload: json!({
                "seat": seat,
                "timeouts": self.timeouts[seat],
            }),
        }];

        if self.timeouts[seat] >= MAX_TIMEOUTS {
            let reason = if is_timeout {
                "timeout_limit"
            } else {
                "skip_limit"
            };
            self.eliminate_seat(seat, reason, &mut events);
        }

        if !self.check_auto_draw(&mut events) && self.phase == Phase::Playing {
            self.advance_turn_after(seat, &mut events);
        }

        Ok(events)
    }

    fn handle_surrender(&mut self, seat: Seat) -> Result<Vec<GameEvent>, GameError> {
        if self.phase != Phase::Playing {
            return Err(GameError::InvalidPhase(
                "surrender is only allowed during playing".into(),
            ));
        }
        if self.eliminated[seat] {
            return Err(GameError::IllegalMove("seat is already eliminated".into()));
        }
        if self.total_plies < SURRENDER_MIN_PLIES {
            return Err(GameError::IllegalMove(format!(
                "surrender requires at least {SURRENDER_MIN_PLIES} plies"
            )));
        }

        let was_turn = self.current_turn == Some(seat);
        let mut events = Vec::new();
        self.eliminate_seat(seat, "surrender", &mut events);
        self.check_draw_unanimity(&mut events);

        if self.phase == Phase::Playing && was_turn {
            self.advance_turn_after(seat, &mut events);
        }
        Ok(events)
    }

    fn handle_offer_draw(&mut self, seat: Seat) -> Result<Vec<GameEvent>, GameError> {
        if self.phase != Phase::Playing {
            return Err(GameError::InvalidPhase(
                "draw offer is only allowed during playing".into(),
            ));
        }
        if self.eliminated[seat] {
            return Err(GameError::IllegalMove(
                "eliminated seat cannot offer draw".into(),
            ));
        }
        if self.draw_offer_from.is_some() {
            return Err(GameError::IllegalMove(
                "a draw offer is already pending".into(),
            ));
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

    fn handle_respond_draw(
        &mut self,
        seat: Seat,
        accept: bool,
    ) -> Result<Vec<GameEvent>, GameError> {
        if self.phase != Phase::Playing {
            return Err(GameError::InvalidPhase(
                "draw response is only allowed during playing".into(),
            ));
        }
        if self.eliminated[seat] {
            return Err(GameError::IllegalMove(
                "eliminated seat cannot respond to draw".into(),
            ));
        }
        if self.draw_offer_from.is_none() {
            return Err(GameError::IllegalMove("no pending draw offer".into()));
        }
        if self.draw_accepted[seat] {
            return Err(GameError::IllegalMove(
                "already accepted this draw offer".into(),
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
            return Ok(events);
        }

        self.draw_accepted[seat] = true;
        events.push(GameEvent {
            kind: "draw_accepted".into(),
            payload: json!({ "seat": seat }),
        });
        self.check_draw_unanimity(&mut events);
        Ok(events)
    }
    /// Omniscient view strictly for post-game replay recording (never sent during live matches).
    pub fn replay_view(&self) -> JunqiView {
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
        JunqiView {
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

/// Resolves combat between `attacker` and `defender`.
/// Returns `(outcome, attacker_survives, defender_survives, flag_captured)`.
pub(crate) fn resolve_combat(
    attacker: PieceKind,
    defender: PieceKind,
) -> (BattleOutcome, bool, bool, bool) {
    if defender == PieceKind::Flag {
        return if attacker == PieceKind::Bomb {
            (BattleOutcome::FlagCaptured, false, false, true)
        } else {
            (BattleOutcome::FlagCaptured, true, false, true)
        };
    }

    if attacker == PieceKind::Bomb || defender == PieceKind::Bomb {
        return (BattleOutcome::MutualDestruction, false, false, false);
    }

    if defender == PieceKind::Mine {
        return if attacker == PieceKind::Engineer {
            (BattleOutcome::AttackerWins, true, false, false)
        } else {
            (BattleOutcome::DefenderWins, false, true, false)
        };
    }

    match (attacker.rank(), defender.rank()) {
        (Some(ar), Some(dr)) => {
            if ar > dr {
                (BattleOutcome::AttackerWins, true, false, false)
            } else if ar < dr {
                (BattleOutcome::DefenderWins, false, true, false)
            } else {
                (BattleOutcome::MutualDestruction, false, false, false)
            }
        }
        _ => (BattleOutcome::MutualDestruction, false, false, false),
    }
}

impl Game for JunqiGame {
    type Action = JunqiAction;
    type View = JunqiView;

    fn apply(&mut self, seat: Seat, action: Self::Action) -> Result<Vec<GameEvent>, GameError> {
        Self::validate_seat(seat)?;
        if self.phase == Phase::Finished {
            return Err(GameError::AlreadyFinished);
        }

        match action {
            JunqiAction::SwapSetup { node_a, node_b } => {
                self.handle_swap_setup(seat, node_a, node_b)
            }
            JunqiAction::LoadPreset { preset } => self.handle_load_preset(seat, preset),
            JunqiAction::ConfirmSetup => self.handle_confirm_setup(seat, false),
            JunqiAction::Move { from, to } => self.handle_move(seat, from, to),
            JunqiAction::Skip => self.handle_skip_or_timeout(seat, false),
            JunqiAction::Surrender => self.handle_surrender(seat),
            JunqiAction::OfferDraw => self.handle_offer_draw(seat),
            JunqiAction::RespondDraw { accept } => self.handle_respond_draw(seat, accept),
        }
    }

    fn on_timeout(&mut self, seat: Seat) -> Result<Vec<GameEvent>, GameError> {
        Self::validate_seat(seat)?;
        match self.phase {
            Phase::Finished => Err(GameError::AlreadyFinished),
            Phase::Setup => self.handle_confirm_setup(seat, true),
            Phase::Playing => self.handle_skip_or_timeout(seat, true),
        }
    }

    fn on_disconnect_timeout(&mut self, seat: Seat) -> Result<Vec<GameEvent>, GameError> {
        Self::validate_seat(seat)?;
        if self.phase == Phase::Finished {
            return Err(GameError::AlreadyFinished);
        }
        if self.eliminated[seat] {
            return Ok(Vec::new());
        }

        let mut events = Vec::new();
        let was_turn = self.current_turn == Some(seat);
        self.setup_ready[seat] = true;
        self.eliminate_seat(seat, "disconnect_timeout", &mut events);

        if self.phase == Phase::Setup {
            self.maybe_start_playing(&mut events);
        } else if self.phase == Phase::Playing {
            self.check_draw_unanimity(&mut events);
            if self.phase == Phase::Playing && was_turn {
                self.advance_turn_after(seat, &mut events);
            }
        }

        Ok(events)
    }

    fn view(&self, viewer: Viewer) -> Self::View {
        let my_seat = match viewer {
            Viewer::Player { seat } => Some(seat),
            Viewer::Spectator => None,
        };

        let mut pieces = Vec::new();
        for (node_id, slot) in self.board.iter().enumerate() {
            let Some(piece) = slot else {
                continue;
            };
            let visible = self.phase == Phase::Finished
                || piece.revealed
                || my_seat == Some(piece.seat);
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

        JunqiView {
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
        self.current_turn
    }

    fn active_timer_seats(&self) -> Vec<Seat> {
        match self.phase {
            Phase::Setup => (0..SEAT_COUNT)
                .filter(|&s| !self.setup_ready[s] && !self.eliminated[s])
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
    use std::collections::{HashMap, HashSet};

    use super::*;

    fn start_playing_game() -> JunqiGame {
        let mut game = JunqiGame::new();
        for seat in 0..SEAT_COUNT {
            game.apply(seat, JunqiAction::ConfirmSetup).unwrap();
        }
        assert_eq!(game.phase(), Phase::Playing);
        assert_eq!(game.current_turn(), Some(0));
        game
    }

    fn empty_playing_game(turn: Seat) -> JunqiGame {
        JunqiGame {
            board: [None; NODE_COUNT],
            phase: Phase::Playing,
            current_turn: Some(turn),
            setup_ready: [true; SEAT_COUNT],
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
        }
    }

    fn place(game: &mut JunqiGame, node: u16, seat: Seat, kind: PieceKind) {
        game.board[usize::from(node)] = Some(Piece {
            id: node + 1,
            seat,
            kind,
            revealed: false,
        });
    }

    /// Places a dummy flag + movable platoon for each alive seat so elimination checks don't
    /// trigger unintentionally during focused movement/combat tests.
    fn place_life_support(game: &mut JunqiGame, seats: &[Seat]) {
        for &seat in seats {
            let flag_node = quadrant_node(seat, 5, 3);
            if game.board[usize::from(flag_node)].is_none() {
                place(game, flag_node, seat, PieceKind::Flag);
            }
            let backup_node = quadrant_node(seat, 3, 2);
            if game.board[usize::from(backup_node)].is_none() {
                place(game, backup_node, seat, PieceKind::Platoon);
            }
        }
    }

    #[test]
    fn board_graph_node_counts_and_symmetry() {
        let g = board_graph();
        let camps = g.node_kinds.iter().filter(|&&k| k == NodeKind::Camp).count();
        let hqs = g.node_kinds.iter().filter(|&&k| k == NodeKind::Hq).count();
        let posts = g.node_kinds.iter().filter(|&&k| k == NodeKind::Post).count();
        let palace = g.node_kinds.iter().filter(|&&k| k == NodeKind::Palace).count();
        assert_eq!(camps, 20);
        assert_eq!(hqs, 8);
        assert_eq!(posts, 92);
        assert_eq!(palace, 9);
        assert_eq!(camps + hqs + posts + palace, NODE_COUNT);

        // Road graph symmetry and camp 8-adjacency.
        for a in 0..NODE_COUNT {
            for &b in &g.road_neighbors[a] {
                assert!(
                    g.road_neighbors[usize::from(b)].contains(&(a as u16)),
                    "asymmetric road edge {a} -> {b}"
                );
            }
            if g.node_kinds[a] == NodeKind::Camp {
                assert_eq!(
                    g.road_neighbors[a].len(),
                    8,
                    "camp {a} must have 8 road neighbors"
                );
            }
        }

        // Railway graph symmetry, exact node & edge counts, and single connected component.
        let mut rail_edges = HashSet::new();
        for a in 0..NODE_COUNT {
            for &b in &g.rail_neighbors[a] {
                assert!(
                    g.rail_neighbors[usize::from(b)].contains(&(a as u16)),
                    "asymmetric rail edge {a} -> {b}"
                );
                let edge = if (a as u16) < b {
                    (a as u16, b)
                } else {
                    (b, a as u16)
                };
                rail_edges.insert(edge);
            }
        }
        let rail_nodes: Vec<usize> = (0..NODE_COUNT).filter(|&i| g.is_rail[i]).collect();
        assert_eq!(rail_nodes.len(), 73);
        assert_eq!(rail_edges.len(), 92);

        // BFS from palace center 124 must reach all 73 railway nodes.
        let mut seen = HashSet::new();
        let mut q = VecDeque::new();
        seen.insert(124u16);
        q.push_back(124u16);
        while let Some(u) = q.pop_front() {
            for &v in &g.rail_neighbors[usize::from(u)] {
                if seen.insert(v) {
                    q.push_back(v);
                }
            }
        }
        assert_eq!(seen.len(), 73);
    }

    #[test]
    fn board_graph_frontline_spurs_and_corner_arcs() {
        let g = board_graph();
        let has_rail = |a: u16, b: u16| g.rail_neighbors[usize::from(a)].contains(&b);

        // South spurs
        assert!(has_rail(quadrant_node(0, 0, 0), 126));
        assert!(has_rail(quadrant_node(0, 0, 2), 127));
        assert!(has_rail(quadrant_node(0, 0, 4), 128));
        // East spurs
        assert!(has_rail(quadrant_node(1, 0, 0), 128));
        assert!(has_rail(quadrant_node(1, 0, 2), 125));
        assert!(has_rail(quadrant_node(1, 0, 4), 122));
        // North spurs
        assert!(has_rail(quadrant_node(2, 0, 0), 122));
        assert!(has_rail(quadrant_node(2, 0, 2), 121));
        assert!(has_rail(quadrant_node(2, 0, 4), 120));
        // West spurs
        assert!(has_rail(quadrant_node(3, 0, 0), 120));
        assert!(has_rail(quadrant_node(3, 0, 2), 123));
        assert!(has_rail(quadrant_node(3, 0, 4), 126));

        // Col 1 and Col 3 have NO direct rail spur to palace
        assert!(!has_rail(quadrant_node(0, 0, 1), 126));
        assert!(!has_rail(quadrant_node(0, 0, 1), 127));
        assert!(!has_rail(quadrant_node(0, 0, 3), 127));
        assert!(!has_rail(quadrant_node(0, 0, 3), 128));

        // 4 curved outer corner arcs
        assert!(has_rail(quadrant_node(0, 0, 4), quadrant_node(1, 0, 0))); // SE
        assert!(has_rail(quadrant_node(1, 0, 4), quadrant_node(2, 0, 0))); // NE
        assert!(has_rail(quadrant_node(2, 0, 4), quadrant_node(3, 0, 0))); // NW
        assert!(has_rail(quadrant_node(3, 0, 4), quadrant_node(0, 0, 0))); // SW
    }

    #[test]
    fn non_engineer_slides_straight_through_palace_and_along_corner_arcs() {
        let mut game = empty_playing_game(0);
        let start = quadrant_node(0, 3, 4); // South col 4
        place(&mut game, start, 0, PieceKind::Commander);

        let targets = game.legal_targets_from(0, start);
        // Straight North through palace all the way to North (4,0):
        assert!(targets.contains(&quadrant_node(0, 0, 4)));
        assert!(targets.contains(&128));
        assert!(targets.contains(&125));
        assert!(targets.contains(&122));
        assert!(targets.contains(&quadrant_node(2, 0, 0)));
        assert!(targets.contains(&quadrant_node(2, 4, 0)));
        // Curved Arc SE into East col 0 all the way to East (4,0):
        assert!(targets.contains(&quadrant_node(1, 0, 0)));
        assert!(targets.contains(&quadrant_node(1, 4, 0)));
        // Cannot turn right angle onto South Row 0 (0,3), nor turn inside Palace (127), nor turn onto East Row 0 (0,1):
        assert!(!targets.contains(&quadrant_node(0, 0, 3)));
        assert!(!targets.contains(&127));
        assert!(!targets.contains(&quadrant_node(1, 0, 1)));
    }

    #[test]
    fn non_engineer_all_four_corner_arcs_bidirectional() {
        for seat in 0..SEAT_COUNT {
            let next = (seat + 1) % SEAT_COUNT;
            let mut game = empty_playing_game(seat);
            let a = quadrant_node(seat, 2, 4);
            let b = quadrant_node(next, 2, 0);
            place(&mut game, a, seat, PieceKind::Division);
            assert!(
                game.legal_targets_from(seat, a).contains(&b),
                "arc from seat {seat} col 4 to seat {next} col 0 failed"
            );

            let mut game_rev = empty_playing_game(next);
            place(&mut game_rev, b, next, PieceKind::Division);
            assert!(
                game_rev.legal_targets_from(next, b).contains(&a),
                "reverse arc from seat {next} col 0 to seat {seat} col 4 failed"
            );
        }
    }

    #[test]
    fn non_engineer_blocked_on_rail_cannot_jump() {
        let mut game = empty_playing_game(0);
        let start = quadrant_node(0, 4, 0);
        place(&mut game, start, 0, PieceKind::Corps);
        // Enemy at 126 blocks straight path into 123, 120, North col 4.
        place(&mut game, 126, 1, PieceKind::Company);
        // Ally at South (0,0) blocks further movement? Wait: let's test enemy at 126 first.
        let targets = game.legal_targets_from(0, start);
        assert!(targets.contains(&126)); // can capture enemy at 126
        assert!(!targets.contains(&123)); // cannot jump past 126
        assert!(!targets.contains(&quadrant_node(2, 0, 4)));

        // Friendly blocker at South (2,0) stops before (2,0).
        place(&mut game, quadrant_node(0, 2, 0), 2, PieceKind::Platoon); // ally (seat 2)
        let targets_blocked = game.legal_targets_from(0, start);
        assert!(targets_blocked.contains(&quadrant_node(0, 3, 0)));
        assert!(!targets_blocked.contains(&quadrant_node(0, 2, 0))); // cannot attack ally
        assert!(!targets_blocked.contains(&quadrant_node(0, 1, 0))); // cannot jump ally
    }

    #[test]
    fn engineer_bfs_turns_corners_and_respects_blockers() {
        let mut game = empty_playing_game(0);
        let start = quadrant_node(0, 4, 2); // South back rail center
        place(&mut game, start, 0, PieceKind::Engineer);
        // Place enemy deep on North back rail center and East row 4.
        let enemy_north = quadrant_node(2, 4, 2);
        let enemy_east = quadrant_node(1, 4, 3);
        place(&mut game, enemy_north, 1, PieceKind::Mine);
        place(&mut game, enemy_east, 3, PieceKind::Company);

        let targets = game.legal_targets_from(0, start);
        assert!(targets.contains(&enemy_north));
        assert!(targets.contains(&enemy_east));
        assert!(targets.contains(&124)); // palace center reachable via corner turns

        // Completely seal South row 4 on both sides of (4,2): (4,1) and (4,3)
        place(&mut game, quadrant_node(0, 4, 1), 0, PieceKind::Platoon);
        place(&mut game, quadrant_node(0, 4, 3), 2, PieceKind::Platoon);
        let sealed = game.legal_targets_from(0, start);
        assert!(!sealed.contains(&enemy_north));
        assert!(!sealed.contains(&enemy_east));
        assert!(!sealed.contains(&124));
    }

    #[test]
    fn presets_have_exact_25_pieces_and_valid_placements() {
        let expected: HashMap<PieceKind, usize> = HashMap::from([
            (PieceKind::Flag, 1),
            (PieceKind::Commander, 1),
            (PieceKind::Corps, 1),
            (PieceKind::Division, 2),
            (PieceKind::Brigade, 2),
            (PieceKind::Regiment, 2),
            (PieceKind::Battalion, 2),
            (PieceKind::Company, 3),
            (PieceKind::Platoon, 3),
            (PieceKind::Engineer, 3),
            (PieceKind::Bomb, 2),
            (PieceKind::Mine, 3),
        ]);

        for preset in [Preset::Standard, Preset::Defensive, Preset::Aggressive] {
            let layout = preset_layout(preset);
            assert_eq!(layout.len(), 25);
            let mut counts: HashMap<PieceKind, usize> = HashMap::new();
            for (&(r, c), &kind) in SETUP_SLOTS.iter().zip(layout.iter()) {
                *counts.entry(kind).or_insert(0) += 1;
                for seat in 0..SEAT_COUNT {
                    let node = quadrant_node(seat, r, c);
                    validate_setup_placement(seat, node, kind)
                        .unwrap_or_else(|e| panic!("preset {preset:?} invalid at ({r},{c}): {e}"));
                }
            }
            assert_eq!(counts, expected, "preset {preset:?} piece count mismatch");
        }
    }

    #[test]
    fn setup_validation_and_timeout_auto_confirm() {
        let mut game = JunqiGame::new();
        assert_eq!(game.phase(), Phase::Setup);
        assert_eq!(game.active_timer_seats(), vec![0, 1, 2, 3]);

        // Standard preset has Flag at (5,1), Bomb at (1,0), Mine at (4,1).
        // 1) Flag can swap to other HQ (5,3).
        let evs = game
            .apply(
                0,
                JunqiAction::SwapSetup {
                    node_a: quadrant_node(0, 5, 1),
                    node_b: quadrant_node(0, 5, 3),
                },
            )
            .unwrap();
        assert_eq!(evs[0].kind, "setup_updated");
        assert!(evs[0].payload.get("node_a").is_none());

        // 2) Flag cannot swap out of HQ to (5,0).
        assert!(
            game.apply(
                0,
                JunqiAction::SwapSetup {
                    node_a: quadrant_node(0, 5, 3),
                    node_b: quadrant_node(0, 5, 0),
                },
            )
            .is_err()
        );

        // 3) Bomb at (1,0) cannot swap to frontline (0,0).
        assert!(
            game.apply(
                0,
                JunqiAction::SwapSetup {
                    node_a: quadrant_node(0, 1, 0),
                    node_b: quadrant_node(0, 0, 0),
                },
            )
            .is_err()
        );

        // 4) Mine at (4,1) cannot swap to row 3 (3,0).
        assert!(
            game.apply(
                0,
                JunqiAction::SwapSetup {
                    node_a: quadrant_node(0, 4, 1),
                    node_b: quadrant_node(0, 3, 0),
                },
            )
            .is_err()
        );

        // 5) Cannot swap into camp (1,1) or another seat's quadrant.
        assert!(
            game.apply(
                0,
                JunqiAction::SwapSetup {
                    node_a: quadrant_node(0, 0, 0),
                    node_b: quadrant_node(0, 1, 1),
                },
            )
            .is_err()
        );
        assert!(
            game.apply(
                0,
                JunqiAction::SwapSetup {
                    node_a: quadrant_node(0, 0, 0),
                    node_b: quadrant_node(1, 0, 0),
                },
            )
            .is_err()
        );

        // Load presets & confirm seats 0, 1, 2; timeout seat 3.
        game.apply(1, JunqiAction::LoadPreset { preset: Preset::Defensive })
            .unwrap();
        game.apply(2, JunqiAction::LoadPreset { preset: Preset::Aggressive })
            .unwrap();
        game.apply(0, JunqiAction::ConfirmSetup).unwrap();
        assert_eq!(game.active_timer_seats(), vec![1, 2, 3]);
        // Cannot swap after confirm.
        assert!(
            game.apply(
                0,
                JunqiAction::SwapSetup {
                    node_a: quadrant_node(0, 0, 0),
                    node_b: quadrant_node(0, 0, 1),
                },
            )
            .is_err()
        );

        game.apply(1, JunqiAction::ConfirmSetup).unwrap();
        game.apply(2, JunqiAction::ConfirmSetup).unwrap();
        assert_eq!(game.active_timer_seats(), vec![3]);
        game.on_timeout(3).unwrap();

        assert_eq!(game.phase(), Phase::Playing);
        assert_eq!(game.current_turn(), Some(0));
        assert_eq!(game.active_timer_seats(), vec![0]);
    }

    #[test]
    fn camp_sanctuary_and_hq_immobility() {
        let mut game = empty_playing_game(0);
        place_life_support(&mut game, &[0, 1, 2, 3]);

        // Enemy inside camp (1,1) of seat 0 cannot be attacked, not even by Bomb!
        let camp = quadrant_node(0, 1, 1);
        let adj = quadrant_node(0, 0, 0);
        let camp2 = quadrant_node(0, 2, 2);
        place(&mut game, camp, 1, PieceKind::Platoon);
        place(&mut game, adj, 0, PieceKind::Bomb);
        place(&mut game, camp2, 0, PieceKind::Commander);

        assert!(!game.legal_targets_from(0, adj).contains(&camp));
        assert!(!game.legal_targets_from(0, camp2).contains(&camp));

        // Piece inside camp CAN move out to attack enemy on adjacent non-camp node!
        let mut game2 = empty_playing_game(1);
        place_life_support(&mut game2, &[0, 1, 2, 3]);
        place(&mut game2, camp, 1, PieceKind::Commander);
        place(&mut game2, adj, 0, PieceKind::Platoon);
        assert!(game2.legal_targets_from(1, camp).contains(&adj));
        game2.apply(1, JunqiAction::Move { from: camp, to: adj }).unwrap();
        assert_eq!(game2.board[usize::from(adj)].unwrap().seat, 1);
        assert!(game2.board[usize::from(camp)].is_none());

        // Any piece inside ANY HQ is immobile (even a Commander inside an HQ).
        let hq = quadrant_node(1, 5, 1);
        place(&mut game, hq, 0, PieceKind::Commander);
        assert!(game.legal_targets_from(0, hq).is_empty());

        // Friendly fire forbidden (teammate seat 2 cannot be attacked by seat 0).
        let ally_node = quadrant_node(0, 0, 1);
        place(&mut game, ally_node, 2, PieceKind::Platoon);
        assert!(!game.legal_targets_from(0, adj).contains(&ally_node));
    }

    #[test]
    fn combat_matrix_and_commander_death_reveals_flag() {
        // 1) Higher rank beats lower rank
        assert_eq!(
            resolve_combat(PieceKind::Commander, PieceKind::Corps),
            (BattleOutcome::AttackerWins, true, false, false)
        );
        assert_eq!(
            resolve_combat(PieceKind::Platoon, PieceKind::Company),
            (BattleOutcome::DefenderWins, false, true, false)
        );
        // 2) Equal rank -> mutual destruction
        assert_eq!(
            resolve_combat(PieceKind::Division, PieceKind::Division),
            (BattleOutcome::MutualDestruction, false, false, false)
        );
        // 3) Bomb vs anything (except Flag) -> mutual destruction
        assert_eq!(
            resolve_combat(PieceKind::Bomb, PieceKind::Commander),
            (BattleOutcome::MutualDestruction, false, false, false)
        );
        assert_eq!(
            resolve_combat(PieceKind::Bomb, PieceKind::Mine),
            (BattleOutcome::MutualDestruction, false, false, false)
        );
        assert_eq!(
            resolve_combat(PieceKind::Commander, PieceKind::Bomb),
            (BattleOutcome::MutualDestruction, false, false, false)
        );
        // 4) Bomb vs Flag -> Flag captured, Bomb dies too
        assert_eq!(
            resolve_combat(PieceKind::Bomb, PieceKind::Flag),
            (BattleOutcome::FlagCaptured, false, false, true)
        );
        // 5) Mine: Engineer wins; Commander dies and Mine stays!
        assert_eq!(
            resolve_combat(PieceKind::Engineer, PieceKind::Mine),
            (BattleOutcome::AttackerWins, true, false, false)
        );
        assert_eq!(
            resolve_combat(PieceKind::Commander, PieceKind::Mine),
            (BattleOutcome::DefenderWins, false, true, false)
        );

        // Commander vs Commander -> BOTH flags revealed!
        let mut game = empty_playing_game(0);
        place_life_support(&mut game, &[0, 1, 2, 3]);
        place(&mut game, 124, 0, PieceKind::Commander);
        place(&mut game, 125, 1, PieceKind::Commander);
        game.apply(0, JunqiAction::Move { from: 124, to: 125 }).unwrap();
        assert!(game.board[124].is_none());
        assert!(game.board[125].is_none());
        assert!(game.commander_dead[0]);
        assert!(game.commander_dead[1]);
        assert!(game.board[usize::from(quadrant_node(0, 5, 3))].unwrap().revealed);
        assert!(game.board[usize::from(quadrant_node(1, 5, 3))].unwrap().revealed);

        // Commander hits Mine -> Commander dies, Mine stays, Commander's Flag revealed!
        let mut game2 = empty_playing_game(0);
        place_life_support(&mut game2, &[0, 1, 2, 3]);
        let mine_node = quadrant_node(1, 4, 0);
        let cmd_node = quadrant_node(1, 3, 0);
        place(&mut game2, cmd_node, 0, PieceKind::Commander);
        place(&mut game2, mine_node, 1, PieceKind::Mine);
        game2
            .apply(0, JunqiAction::Move { from: cmd_node, to: mine_node })
            .unwrap();
        assert!(game2.board[usize::from(cmd_node)].is_none());
        assert_eq!(game2.board[usize::from(mine_node)].unwrap().kind, PieceKind::Mine);
        assert!(game2.commander_dead[0]);
        assert!(game2.board[usize::from(quadrant_node(0, 5, 3))].unwrap().revealed);
    }

    #[test]
    fn flag_capture_eliminates_seat_and_second_capture_ends_game() {
        let mut game = empty_playing_game(0);
        place_life_support(&mut game, &[0, 1, 2, 3]);

        // Seat 0 Bomb captures Seat 1 Flag at (5,3) -> Bomb dies, Seat 1 eliminated, Seat 3 continues.
        let s1_flag = quadrant_node(1, 5, 3);
        let s1_adj = quadrant_node(1, 4, 3);
        place(&mut game, s1_adj, 0, PieceKind::Bomb);
        game.apply(0, JunqiAction::Move { from: s1_adj, to: s1_flag })
            .unwrap();

        assert!(game.eliminated[1]);
        assert!(game.board[usize::from(s1_flag)].is_none()); // Bomb also died
        assert!(game.board.iter().all(|s| !matches!(s, Some(p) if p.seat == 1)));
        assert_eq!(game.phase(), Phase::Playing);
        // Seat 1 skipped -> Seat 2's turn!
        assert_eq!(game.current_turn(), Some(2));

        // Seat 2 Platoon captures Seat 3 Flag -> Team {1,3} eliminated -> Team {0,2} wins!
        let s3_flag = quadrant_node(3, 5, 3);
        let s3_adj = quadrant_node(3, 4, 3);
        place(&mut game, s3_adj, 2, PieceKind::Platoon);
        game.apply(2, JunqiAction::Move { from: s3_adj, to: s3_flag })
            .unwrap();

        assert_eq!(game.phase(), Phase::Finished);
        assert_eq!(game.current_turn(), None);
        let outcome = game.outcome().unwrap();
        assert!(!outcome.is_draw);
        assert_eq!(outcome.winners, vec![0, 2]);
    }

    #[test]
    fn no_legal_moves_timeout_limit_surrender_and_disconnect() {
        // 1) No legal moves on turn eliminates player automatically.
        let mut game = empty_playing_game(0);
        place_life_support(&mut game, &[0, 2, 3]);
        // Seat 1 has ONLY a Flag (no movable pieces).
        place(&mut game, quadrant_node(1, 5, 3), 1, PieceKind::Flag);
        // Seat 0 makes a quiet move; Seat 1's turn arrives -> eliminated -> advances to Seat 2!
        game.apply(
            0,
            JunqiAction::Move {
                from: quadrant_node(0, 3, 2),
                to: quadrant_node(0, 2, 2),
            },
        )
        .unwrap();
        assert!(game.eliminated[1]);
        assert_eq!(game.current_turn(), Some(2));

        // 2) Surrender rejected before 20 plies, accepted at >= 20 plies.
        assert!(game.apply(3, JunqiAction::Surrender).is_err());
        game.total_plies = 20;
        game.apply(3, JunqiAction::Surrender).unwrap();
        assert_eq!(game.phase(), Phase::Finished);
        assert_eq!(game.outcome().unwrap().winners, vec![0, 2]);

        // 3) 5 timeouts/skips eliminates seat.
        let mut tgame = start_playing_game();
        for i in 0..4 {
            tgame.on_timeout(0).unwrap();
            assert!(!tgame.eliminated[0], "should survive timeout {}", i + 1);
            // Advance through seats 1, 2, 3 via skip
            tgame.apply(1, JunqiAction::Skip).unwrap();
            tgame.apply(2, JunqiAction::Skip).unwrap();
            tgame.apply(3, JunqiAction::Skip).unwrap();
        }
        tgame.on_timeout(0).unwrap(); // 5th timeout
        assert!(tgame.eliminated[0]);
        assert_eq!(tgame.phase(), Phase::Playing); // ally seat 2 still alive
        assert_eq!(tgame.current_turn(), Some(1));

        // 4) Disconnect timeout eliminates seat 2 -> Team {0,2} dead -> Team {1,3} wins!
        tgame.on_disconnect_timeout(2).unwrap();
        assert_eq!(tgame.phase(), Phase::Finished);
        assert_eq!(tgame.outcome().unwrap().winners, vec![1, 3]);
    }

    #[test]
    fn auto_draw_70_plies_and_unanimous_draw_agreement() {
        // 1) Auto-draw at 70 plies without capture.
        let mut game = empty_playing_game(0);
        place_life_support(&mut game, &[0, 1, 2, 3]);
        game.no_capture_plies = 69;
        game.apply(
            0,
            JunqiAction::Move {
                from: quadrant_node(0, 3, 2),
                to: quadrant_node(0, 2, 2),
            },
        )
        .unwrap();
        assert_eq!(game.phase(), Phase::Finished);
        assert!(game.outcome().unwrap().is_draw);

        // 2) Unanimous draw among alive players (3 alive after seat 1 eliminated).
        let mut dgame = empty_playing_game(0);
        place_life_support(&mut dgame, &[0, 2, 3]);
        dgame.eliminated[1] = true;

        dgame.apply(0, JunqiAction::OfferDraw).unwrap();
        assert_eq!(dgame.draw_offer_from, Some(0));
        // Seat 3 declines -> clears offer.
        dgame.apply(3, JunqiAction::RespondDraw { accept: false }).unwrap();
        assert_eq!(dgame.draw_offer_from, None);

        // Seat 0 offers again; Seat 2 and Seat 3 accept -> Draw!
        dgame.apply(0, JunqiAction::OfferDraw).unwrap();
        dgame.apply(2, JunqiAction::RespondDraw { accept: true }).unwrap();
        assert_eq!(dgame.phase(), Phase::Playing);
        dgame.apply(3, JunqiAction::RespondDraw { accept: true }).unwrap();
        assert_eq!(dgame.phase(), Phase::Finished);
        assert!(dgame.outcome().unwrap().is_draw);

        // 3) If all surviving players had already accepted a draw offer and the lone holdout
        // is eliminated (e.g. via timeout limit), draw unanimity resolves immediately.
        let mut egame = empty_playing_game(0);
        place_life_support(&mut egame, &[0, 1, 2, 3]);
        egame.apply(0, JunqiAction::OfferDraw).unwrap();
        egame.apply(1, JunqiAction::RespondDraw { accept: true }).unwrap();
        egame.apply(2, JunqiAction::RespondDraw { accept: true }).unwrap();
        let mut ev = Vec::new();
        egame.eliminate_seat(3, "timeout_limit", &mut ev);
        assert_eq!(egame.phase(), Phase::Finished);
        assert!(egame.outcome().unwrap().is_draw);
        assert_eq!(egame.outcome().unwrap().reason, "draw_agreed");
    }

    #[test]
    fn hidden_info_strict_json_isolation_for_opponent_teammate_and_spectator() {
        let game = start_playing_game();

        let assert_hidden = |viewer: Viewer, allowed_seat: Option<Seat>, expect_legal: bool| {
            let view = game.view(viewer);
            let json = serde_json::to_value(&view).unwrap();
            let pieces = json["pieces"].as_array().unwrap();
            assert_eq!(pieces.len(), 100);
            for p in pieces {
                let p_seat = p["seat"].as_u64().unwrap() as usize;
                let revealed = p["revealed"].as_bool().unwrap();
                if Some(p_seat) == allowed_seat || revealed {
                    assert!(
                        p["kind"].is_string(),
                        "viewer {viewer:?} should see own/revealed piece kind"
                    );
                } else {
                    assert!(
                        p["kind"].is_null(),
                        "HIDDEN INFO LEAK: viewer {viewer:?} saw kind {:?} of seat {p_seat}",
                        p["kind"]
                    );
                }
            }
            let legal = json["legal_targets"].as_array().unwrap();
            if expect_legal {
                assert!(!legal.is_empty());
            } else {
                assert!(
                    legal.is_empty(),
                    "legal_targets should be empty for viewer {viewer:?}"
                );
            }
        };

        // Current turn is seat 0:
        assert_hidden(Viewer::Player { seat: 0 }, Some(0), true);
        assert_hidden(Viewer::Player { seat: 1 }, Some(1), false); // opponent
        assert_hidden(Viewer::Player { seat: 2 }, Some(2), false); // teammate (dark chess!)
        assert_hidden(Viewer::Player { seat: 3 }, Some(3), false); // opponent
        assert_hidden(Viewer::Spectator, None, false);

        // Trigger Commander death -> Seat 0 Flag revealed to ALL, while all other pieces stay hidden,
        // and last_battle JSON exposes zero piece kinds!
        let mut bgame = empty_playing_game(0);
        place_life_support(&mut bgame, &[0, 1, 2, 3]);
        place(&mut bgame, 124, 0, PieceKind::Commander);
        place(&mut bgame, 125, 1, PieceKind::Bomb);
        let events = bgame
            .apply(0, JunqiAction::Move { from: 124, to: 125 })
            .unwrap();

        // Events must never contain attacker_kind / defender_kind / "commander" / "bomb".
        let events_str = serde_json::to_string(&events).unwrap();
        assert!(!events_str.contains("commander"));
        assert!(!events_str.contains("bomb"));

        for viewer in [
            Viewer::Player { seat: 1 },
            Viewer::Player { seat: 2 },
            Viewer::Spectator,
        ] {
            let v_json = serde_json::to_value(bgame.view(viewer)).unwrap();
            let last_battle = &v_json["last_battle"];
            assert!(last_battle.is_object());
            assert!(last_battle.get("attacker_kind").is_none());
            assert!(last_battle.get("defender_kind").is_none());
            assert_eq!(last_battle["outcome"], "mutual_destruction");
            assert_eq!(last_battle["revealed_flag_seats"], json!([0]));

            let pieces = v_json["pieces"].as_array().unwrap();
            let s0_flag = pieces
                .iter()
                .find(|p| p["seat"] == 0 && p["node_id"] == u64::from(quadrant_node(0, 5, 3)))
                .unwrap();
            assert_eq!(s0_flag["revealed"], true);
            assert_eq!(s0_flag["kind"], "flag");

            // Seat 0's other piece (platoon at (3,2)) MUST remain hidden!
            let s0_other = pieces
                .iter()
                .find(|p| p["seat"] == 0 && p["node_id"] == u64::from(quadrant_node(0, 3, 2)))
                .unwrap();
            assert_eq!(s0_other["revealed"], false);
            assert!(s0_other["kind"].is_null());
        }

        // After game finishes, ALL remaining pieces are revealed to spectators too!
        bgame.total_plies = 20;
        bgame.apply(1, JunqiAction::Surrender).unwrap();
        bgame.apply(3, JunqiAction::Surrender).unwrap();
        assert_eq!(bgame.phase(), Phase::Finished);
        let spec_final = serde_json::to_value(bgame.view(Viewer::Spectator)).unwrap();
        for p in spec_final["pieces"].as_array().unwrap() {
            assert!(p["kind"].is_string());
        }
    }

    #[test]
    fn palace_center_and_west_east_straight_sliding() {
        let mut game = empty_playing_game(3);
        let w_start = quadrant_node(3, 4, 0); // West col 0 -> Palace row 0 -> East col 4
        place(&mut game, w_start, 3, PieceKind::Regiment);
        let targets = game.legal_targets_from(3, w_start);
        assert!(targets.contains(&120));
        assert!(targets.contains(&121));
        assert!(targets.contains(&122));
        assert!(targets.contains(&quadrant_node(1, 0, 4)));
        assert!(targets.contains(&quadrant_node(1, 4, 4)));
        // Cannot turn right angle from Palace row 0 onto Palace col 0 (123).
        assert!(!targets.contains(&123));

        // Center of palace (124) slides to all 4 frontline centers, never diagonally to 120/122/126/128.
        let mut cgame = empty_playing_game(0);
        place(&mut cgame, 124, 0, PieceKind::Battalion);
        let ctargets = cgame.legal_targets_from(0, 124);
        assert_eq!(
            ctargets,
            vec![
                quadrant_node(0, 0, 2),
                quadrant_node(1, 0, 2),
                quadrant_node(2, 0, 2),
                quadrant_node(3, 0, 2),
                121,
                123,
                125,
                127,
            ]
        );
    }

    #[test]
    fn setup_disconnect_eliminates_seat_and_starts_with_next_alive() {
        let mut game = JunqiGame::new();
        game.on_disconnect_timeout(0).unwrap();
        assert!(game.eliminated[0]);
        assert!(game.setup_ready[0]);
        assert_eq!(game.active_timer_seats(), vec![1, 2, 3]);
        assert_eq!(game.phase(), Phase::Setup);

        // Remaining 3 seats confirm -> Playing begins on Seat 1 (Seat 0 eliminated).
        game.apply(1, JunqiAction::ConfirmSetup).unwrap();
        game.apply(2, JunqiAction::ConfirmSetup).unwrap();
        game.apply(3, JunqiAction::ConfirmSetup).unwrap();
        assert_eq!(game.phase(), Phase::Playing);
        assert_eq!(game.current_turn(), Some(1));

        // If both teammates disconnect during setup -> surviving team wins immediately.
        let mut game2 = JunqiGame::new();
        game2.on_disconnect_timeout(1).unwrap();
        game2.on_disconnect_timeout(3).unwrap();
        assert_eq!(game2.phase(), Phase::Finished);
        assert_eq!(game2.outcome().unwrap().winners, vec![0, 2]);
    }

    #[test]
    fn protocol_contract_json_actions_and_view_fields() {
        let game = JunqiGame::new();

        // Deserialize every documented action from raw contract JSON.
        let actions = [
            json!({ "action": "swap_setup", "node_a": 0, "node_b": 1 }),
            json!({ "action": "load_preset", "preset": "defensive" }),
            json!({ "action": "confirm_setup" }),
            json!({ "action": "move", "from": 0, "to": 126 }),
            json!({ "action": "skip" }),
            json!({ "action": "surrender" }),
            json!({ "action": "offer_draw" }),
            json!({ "action": "respond_draw", "accept": true }),
        ];
        for raw in actions {
            let _: JunqiAction = serde_json::from_value(raw)
                .expect("every contract action JSON must deserialize cleanly");
        }

        // Verify all required top-level JunqiView keys exist in serialized JSON.
        let view_json = serde_json::to_value(game.view(Viewer::Player { seat: 0 })).unwrap();
        let obj = view_json.as_object().unwrap();
        for key in [
            "stage",
            "my_seat",
            "current_turn",
            "setup_ready",
            "eliminated",
            "timeouts",
            "commander_dead",
            "pieces",
            "legal_targets",
            "last_battle",
            "no_capture_plies",
            "total_plies",
            "draw_offer_from",
            "phase",
            "outcome",
        ] {
            assert!(obj.contains_key(key), "JunqiView missing required key: {key}");
        }

        // Flag and Mine are inherently immobile even outside HQs.
        let mut mgame = empty_playing_game(0);
        place(&mut mgame, quadrant_node(0, 4, 0), 0, PieceKind::Mine);
        place(&mut mgame, quadrant_node(0, 5, 1), 0, PieceKind::Flag);
        assert!(mgame.legal_targets_from(0, quadrant_node(0, 4, 0)).is_empty());
        assert!(mgame.legal_targets_from(0, quadrant_node(0, 5, 1)).is_empty());
    }

    #[test]
    fn full_rank_ordering_chain() {
        let ordered = [
            PieceKind::Commander,
            PieceKind::Corps,
            PieceKind::Division,
            PieceKind::Brigade,
            PieceKind::Regiment,
            PieceKind::Battalion,
            PieceKind::Company,
            PieceKind::Platoon,
            PieceKind::Engineer,
        ];
        for i in 0..ordered.len() {
            assert_eq!(
                resolve_combat(ordered[i], ordered[i]),
                (BattleOutcome::MutualDestruction, false, false, false)
            );
            for j in (i + 1)..ordered.len() {
                assert_eq!(
                    resolve_combat(ordered[i], ordered[j]),
                    (BattleOutcome::AttackerWins, true, false, false)
                );
                assert_eq!(
                    resolve_combat(ordered[j], ordered[i]),
                    (BattleOutcome::DefenderWins, false, true, false)
                );
            }
        }
    }
}
