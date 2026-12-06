export type Seat = number;

export type GameType =
  | 'gomoku'
  | 'xiangqi'
  | 'chess'
  | 'doudizhu3'
  | 'doudizhu4'
  | 'junqi'
  | 'junqi2';

export type RoomStatus = 'waiting' | 'playing' | 'paused' | 'finished';

export type Phase = 'setup' | 'playing' | 'finished';

export interface UserPublic {
  id: string;
  username: string;
}

export interface TimerConfig {
  per_move_secs: number | null;
  total_secs: number | null;
  increment_secs: number | null;
  setup_secs: number | null;
}

export type Viewer =
  | { kind: 'player'; seat: Seat }
  | { kind: 'spectator' };

export interface SeatInfo {
  seat: Seat;
  user_id: string | null;
  username: string | null;
  ready: boolean;
  connected: boolean;
}

export interface SpectatorInfo {
  user_id: string;
  username: string;
}

export interface PauseInfo {
  disconnected_seat: Seat;
  username: string;
  remaining_ms: number;
}

export interface ClockSnapshot {
  config: TimerConfig;
  bank_remaining_ms: Array<number | null>;
  turn_remaining_ms: Array<number | null>;
  paused: boolean;
}

export interface GameOutcome {
  winners: Seat[];
  is_draw: boolean;
  voided: boolean;
  reason: string;
  scores: number[] | null;
}

export interface GameEvent {
  kind: string;
  payload: unknown;
}

export interface RoomSummary {
  id: string;
  code: string;
  name: string;
  game_type: GameType;
  status: RoomStatus;
  host_user_id: string;
  host_username: string;
  player_count: number;
  max_players: number;
  spectator_count: number;
  max_spectators: number;
  allow_spectators: boolean;
  reconnect_grace_secs: number;
  progress: string | null;
  timer: TimerConfig;
}

export interface RoomSnapshot {
  id: string;
  code: string;
  name: string;
  game_type: GameType;
  status: RoomStatus;
  host_user_id: string;
  allow_spectators: boolean;
  reconnect_grace_secs: number;
  viewer: Viewer;
  seats: SeatInfo[];
  spectators: SpectatorInfo[];
  pause: PauseInfo | null;
  clock: ClockSnapshot;
  game: unknown | null;
  outcome: GameOutcome | null;
  last_match_id?: string | null;
  seq: number;
}

export interface ReplayStep {
  step: number;
  elapsed_ms: number;
  actor_seat: Seat | null;
  actor_name: string | null;
  kind: string;
  action: unknown | null;
  summary: string;
  events: GameEvent[];
  view: unknown;
}

export interface MatchPlayerEntry {
  seat: Seat;
  user_id: string | null;
  username: string | null;
}

export interface MatchSummaryItem {
  id: string;
  room_code: string;
  game_type: GameType;
  players: MatchPlayerEntry[];
  outcome: GameOutcome;
  step_count: number;
  finished_at: string;
}

export interface MatchReplayDetail {
  id: string;
  room_code: string;
  game_type: GameType;
  players: MatchPlayerEntry[];
  outcome: GameOutcome;
  steps: ReplayStep[];
  finished_at: string;
}

export interface CreateRoomRequest {
  name?: string | null;
  game_type: GameType;
  timer?: TimerConfig | null;
  allow_spectators?: boolean;
  reconnect_grace_secs?: number | null;
}

export type ClientMessage =
  | { type: 'ready'; payload: { ready: boolean } }
  | { type: 'start' }
  | { type: 'leave' }
  | { type: 'switch_seat'; payload: { seat: Seat } }
  | { type: 'kick'; payload: { seat: Seat } }
  | { type: 'rematch' }
  | { type: 'action'; payload: unknown }
  | { type: 'ping' };

export interface ErrorPayload {
  code: string;
  message: string;
}

export interface RoomEventPayload {
  events: GameEvent[];
  snapshot: RoomSnapshot;
}

export type ServerMessage =
  | { type: 'snapshot'; seq: number; payload: RoomSnapshot }
  | { type: 'event'; seq: number; payload: RoomEventPayload }
  | { type: 'error'; payload: ErrorPayload }
  | { type: 'pong' };

/* ==================== 1. Gomoku ==================== */
export interface GomokuLastMove {
  row: number;
  col: number;
  seat: Seat;
}

export interface GomokuView {
  board: Array<Array<Seat | null>>;
  current_turn: Seat | null;
  last_move: GomokuLastMove | null;
  winning_line: Array<[number, number]> | null;
  move_count: number;
  draw_offer_from: Seat | null;
  phase: Phase;
  outcome: GameOutcome | null;
}

export type GomokuAction =
  | { action: 'place'; row: number; col: number }
  | { action: 'pass' }
  | { action: 'resign' }
  | { action: 'offer_draw' }
  | { action: 'respond_draw'; accept: boolean };

/* ==================== 2. Xiangqi (WXF 2018) ==================== */
export type XiangqiSide = 'red' | 'black';

export type XiangqiPieceKind =
  | 'general'
  | 'advisor'
  | 'elephant'
  | 'horse'
  | 'chariot'
  | 'cannon'
  | 'soldier';

export interface XiangqiPiece {
  side: XiangqiSide;
  kind: XiangqiPieceKind;
}

export interface XiangqiMovePair {
  from: [number, number];
  to: [number, number];
}

export interface XiangqiLastMove {
  from: [number, number];
  to: [number, number];
  captured: XiangqiPiece | null;
}

export interface XiangqiView {
  board: Array<Array<XiangqiPiece | null>>;
  current_turn: Seat | null;
  in_check: XiangqiSide | Seat | null;
  last_move: XiangqiLastMove | null;
  legal_moves: XiangqiMovePair[];
  halfmove_clock: number;
  move_count: number;
  draw_offer_from: Seat | null;
  wxf_notice: string | null;
  phase: Phase;
  outcome: GameOutcome | null;
}

export type XiangqiAction =
  | { action: 'move'; from: [number, number]; to: [number, number] }
  | { action: 'resign' }
  | { action: 'offer_draw' }
  | { action: 'respond_draw'; accept: boolean };

/* ==================== 2b. International Chess (FIDE 8x8) ==================== */
export type ChessSide = 'white' | 'black';

export type ChessPieceKind = 'king' | 'queen' | 'rook' | 'bishop' | 'knight' | 'pawn';

export interface ChessPiece {
  side: ChessSide;
  kind: ChessPieceKind;
}

export interface ChessLastMove {
  from: [number, number];
  to: [number, number];
  captured: ChessPiece | null;
  promotion: ChessPieceKind | null;
  castle: string | null;
}

export interface ChessLegalMove {
  from: [number, number];
  to: [number, number];
  needs_promotion: boolean;
}

export interface ChessView {
  board: Array<Array<ChessPiece | null>>;
  current_turn: Seat | null;
  in_check: ChessSide | null;
  last_move: ChessLastMove | null;
  legal_moves: ChessLegalMove[];
  halfmove_clock: number;
  move_count: number;
  draw_offer_from: Seat | null;
  phase: Phase;
  outcome: GameOutcome | null;
}

export type ChessAction =
  | { action: 'move'; from: [number, number]; to: [number, number]; promotion?: ChessPieceKind }
  | { action: 'resign' }
  | { action: 'offer_draw' }
  | { action: 'respond_draw'; accept: boolean };

/* ==================== 3. Doudizhu 3p & 4p ==================== */
export type CardSuit =
  | 'spade'
  | 'heart'
  | 'club'
  | 'diamond'
  | 'joker_small'
  | 'joker_big';

export interface DoudizhuCard {
  id: number;
  rank: number; // 3..17 (11=J, 12=Q, 13=K, 14=A, 15=2, 16=SmallJoker, 17=BigJoker)
  suit: CardSuit;
}

export interface DoudizhuPlayRecord {
  seat: Seat;
  cards: DoudizhuCard[];
  pattern: string;
  main_rank?: number;
}

export interface DoudizhuTablePlayItem {
  passed: boolean;
  cards: DoudizhuCard[];
  pattern: string | null;
}

export interface DoudizhuView {
  variant: 'doudizhu3' | 'doudizhu4';
  stage: 'bidding' | 'doubling' | 'redoubling' | 'playing' | 'finished' | string;
  current_turn: Seat | null;
  my_seat: Seat | null;
  my_hand: DoudizhuCard[] | null;
  hand_counts: number[];
  landlord: Seat | null;
  highest_bid: number;
  bids: Array<number | null>;
  doubled?: Array<boolean | null>;
  kitty: DoudizhuCard[] | null;
  last_play: DoudizhuPlayRecord | null;
  table_plays: Array<DoudizhuTablePlayItem | null>;
  can_pass: boolean;
  multiplier: number;
  bomb_count: number;
  revealed_hands: Array<DoudizhuCard[]> | null;
  phase: Phase;
  outcome: GameOutcome | null;
}

export type DoudizhuAction =
  | { action: 'bid'; score: 0 | 1 | 2 | 3 }
  | { action: 'double'; double: boolean }
  | { action: 'play'; card_ids: number[] }
  | { action: 'pass' };

/* ==================== 4. Junqi (129-node 2v2) ==================== */
export type JunqiPieceKind =
  | 'flag'
  | 'mine'
  | 'bomb'
  | 'commander'
  | 'corps'
  | 'division'
  | 'brigade'
  | 'regiment'
  | 'battalion'
  | 'company'
  | 'platoon'
  | 'engineer';

export interface JunqiPieceView {
  id: number;
  node_id: number;
  seat: Seat;
  kind: JunqiPieceKind | null;
  revealed: boolean;
}

export interface JunqiLegalTargetGroup {
  from: number;
  targets: number[];
}

export interface JunqiLastBattle {
  ply: number;
  from: number;
  to: number;
  attacker_seat: Seat;
  defender_seat: Seat;
  outcome: 'attacker_wins' | 'defender_wins' | 'mutual_destruction' | 'flag_captured';
  flag_captured: boolean;
  revealed_flag_seats: Seat[];
}

export interface JunqiView {
  stage: 'setup' | 'playing' | 'finished' | string;
  my_seat: Seat | null;
  current_turn: Seat | null;
  setup_ready: boolean[];
  eliminated: boolean[];
  timeouts: number[];
  commander_dead: boolean[];
  pieces: JunqiPieceView[];
  legal_targets: Array<JunqiLegalTargetGroup | { from: number; to: number } | [number, number]>;
  last_battle: JunqiLastBattle | null;
  no_capture_plies: number;
  total_plies: number;
  draw_offer_from: Seat | null;
  draw_accepted?: boolean[];
  phase: Phase;
  outcome: GameOutcome | null;
}

export type JunqiAction =
  | { action: 'swap_setup'; node_a: number; node_b: number }
  | { action: 'load_preset'; preset: 'standard' | 'defensive' | 'aggressive' }
  | { action: 'confirm_setup' }
  | { action: 'move'; from: number; to: number }
  | { action: 'skip' }
  | { action: 'surrender' }
  | { action: 'offer_draw' }
  | { action: 'respond_draw'; accept: boolean };
