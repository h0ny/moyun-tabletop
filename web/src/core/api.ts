import type {
  CreateRoomRequest,
  GameType,
  MatchReplayDetail,
  MatchSummaryItem,
  RoomStatus,
  RoomSummary,
  TimerConfig,
  UserPublic,
} from './types';

export const DEFAULT_RECONNECT_GRACE_SECS = 180;

export class ApiError extends Error {
  readonly status: number;
  readonly code: string;

  constructor(message: string, status: number, code = 'api_error') {
    super(message);
    this.name = 'ApiError';
    this.status = status;
    this.code = code;
  }
}

async function request<T>(path: string, init: RequestInit = {}): Promise<T> {
  const { headers: initHeaders, ...restInit } = init;
  const headers = new Headers({ 'Content-Type': 'application/json' });
  if (initHeaders) {
    new Headers(initHeaders).forEach((val, key) => headers.set(key, val));
  }

  let res: Response;
  try {
    res = await fetch(path, {
      credentials: 'same-origin',
      ...restInit,
      headers,
    });
  } catch {
    throw new ApiError('网络请求失败，请检查连接后重试', 0, 'network_error');
  }

  const text = await res.text();
  let data: unknown = null;
  if (text) {
    try {
      data = JSON.parse(text);
    } catch {
      if (!res.ok) {
        throw new ApiError(res.statusText || `请求失败 (${res.status})`, res.status, 'http_error');
      }
      throw new ApiError('服务器返回格式异常', res.status, 'invalid_json');
    }
  }

  if (!res.ok) {
    const errObj = (data && typeof data === 'object' ? data : null) as
      | { message?: string; error?: string; code?: string }
      | null;
    const msg = errObj?.message || errObj?.error || `请求失败 (${res.status})`;
    throw new ApiError(msg, res.status, errObj?.code ?? 'http_error');
  }

  return (data ?? {}) as T;
}

/* === Health Endpoint === */
export async function fetchHealth(): Promise<{ ok: boolean; db: string }> {
  return request<{ ok: boolean; db: string }>('/healthz', { method: 'GET' });
}

/* === Auth Endpoints === */
export async function fetchMe(): Promise<UserPublic | null> {
  const data = await request<{ user: UserPublic | null }>('/api/auth/me', {
    method: 'GET',
  });
  return data.user ?? null;
}

export async function registerUser(username: string, password: string): Promise<UserPublic> {
  const data = await request<{ user: UserPublic }>('/api/auth/register', {
    method: 'POST',
    body: JSON.stringify({ username, password }),
  });
  return data.user;
}

export async function loginUser(username: string, password: string): Promise<UserPublic> {
  const data = await request<{ user: UserPublic }>('/api/auth/login', {
    method: 'POST',
    body: JSON.stringify({ username, password }),
  });
  return data.user;
}

export async function logoutUser(): Promise<void> {
  await request<unknown>('/api/auth/logout', { method: 'POST' });
}

/* === Room Endpoints === */
export async function listRooms(): Promise<RoomSummary[]> {
  const data = await request<{ rooms: RoomSummary[] }>('/api/rooms', { method: 'GET' });
  return data.rooms ?? [];
}

export async function createRoom(req: CreateRoomRequest): Promise<RoomSummary> {
  const data = await request<{ room: RoomSummary }>('/api/rooms', {
    method: 'POST',
    body: JSON.stringify(req),
  });
  return data.room;
}

export async function joinRoom(id: string): Promise<{ room: RoomSummary; seat: number }> {
  return request<{ room: RoomSummary; seat: number }>(
    `/api/rooms/${encodeURIComponent(id)}/join`,
    { method: 'POST' }
  );
}

export async function spectateRoom(id: string): Promise<RoomSummary> {
  const data = await request<{ room: RoomSummary }>(
    `/api/rooms/${encodeURIComponent(id)}/spectate`,
    { method: 'POST' }
  );
  return data.room;
}

/* === Match History & Replay Endpoints === */
export async function listMatches(): Promise<MatchSummaryItem[]> {
  const data = await request<{ matches: MatchSummaryItem[] }>('/api/matches', { method: 'GET' });
  return data.matches ?? [];
}

export async function getMatchReplay(id: string): Promise<MatchReplayDetail> {
  const data = await request<{ match: MatchReplayDetail }>(
    `/api/matches/${encodeURIComponent(id)}`,
    { method: 'GET' }
  );
  return data.match;
}

/* === Domain Display Helpers === */
export const GAME_LABELS: Record<GameType, string> = {
  gomoku: '五子棋',
  xiangqi: '中国象棋',
  chess: '国际象棋',
  doudizhu3: '三人斗地主',
  doudizhu4: '四人斗地主',
  junqi: '四国军棋',
  junqi2: '双人军棋',
};

export const GAME_SHORT_SEALS: Record<GameType, string> = {
  gomoku: '五子',
  xiangqi: '象棋',
  chess: '国象',
  doudizhu3: '斗三',
  doudizhu4: '斗四',
  junqi: '军棋',
  junqi2: '双军',
};

export const ROOM_STATUS_LABELS: Record<RoomStatus, string> = {
  waiting: '等待中',
  playing: '对局中',
  paused: '暂停中',
  finished: '已结束',
};

export function formatTimerBadge(timer: TimerConfig | null | undefined): string {
  if (!timer) return '不限时';
  if (timer.total_secs && timer.increment_secs) {
    return `${Math.round(timer.total_secs / 60)}分+${timer.increment_secs}秒`;
  }
  if (timer.total_secs) {
    return `${Math.round(timer.total_secs / 60)}分钟包干`;
  }
  if (timer.per_move_secs) {
    return `${timer.per_move_secs}秒/步`;
  }
  return '不限时';
}

export function formatOutcomeReason(reason: string): string {
  const map: Record<string, string> = {
    five_in_a_row: '五连胜',
    board_full: '棋盘落满',
    double_pass: '双方停手',
    resign: '认输',
    agreement: '双方和棋',
    draw_agreed: '双方和棋',
    checkmate: '将死',
    stalemate: '逼和 / 困毙',
    insufficient_material: '子力不足',
    fifty_move_rule: '50 回合规则和棋',
    threefold_repetition: '三次重复局面和棋',
    timeout_insufficient_material: '超时（对方子力不足和棋）',
    natural_move_limit: '50 回合无吃子',
    wxf_perpetual_check: '长将判负',
    wxf_perpetual_chase: '长捉判负',
    wxf_repetition_draw: '重复局面和棋',
    landlord_win: '地主胜',
    landlord_win_spring: '地主春天',
    landlord_win_sweep: '地主全胜',
    farmers_win: '农民胜',
    defenders_win: '农民胜',
    defenders_win_anti_spring: '农民反春',
    farmers_win_single_hand: '农民反春',
    three_all_pass_rounds: '三次流局',
    flag_captured: '扛旗胜出',
    no_legal_moves: '无子可走',
    timeout_limit: '超时 5 次出局',
    skip_limit: '跳过 5 次出局',
    team_eliminated: '全队出局',
    both_teams_eliminated: '双方出局',
    '70_plies_without_capture': '70 步无吃子',
    timeout: '超时',
    disconnect_timeout: '断线超时',
    finished: '对局结束',
  };
  if (Object.prototype.hasOwnProperty.call(map, reason)) return map[reason];
  if (/^seat_\d+_disconnected$/.test(reason)) return '断线超时';
  return reason;
}

export function formatReconnectGrace(secs: number | null | undefined): string {
  const s = secs ?? DEFAULT_RECONNECT_GRACE_SECS;
  if (s >= 60 && s % 60 === 0) {
    return `${s / 60} 分钟`;
  }
  return `${s} 秒`;
}

export function formatMsClock(ms: number | null | undefined): string {
  if (ms == null || ms < 0) return '--:--';
  const totalSecs = Math.ceil(ms / 1000);
  const mins = Math.floor(totalSecs / 60);
  const secs = totalSecs % 60;
  return `${String(mins).padStart(2, '0')}:${String(secs).padStart(2, '0')}`;
}
