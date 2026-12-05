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

async function request<T>(path: string, init?: RequestInit): Promise<T> {
  const res = await fetch(path, {
    credentials: 'same-origin',
    headers: {
      'Content-Type': 'application/json',
      ...(init?.headers ?? {}),
    },
    ...init,
  });

  const text = await res.text();
  let data: unknown = null;
  if (text) {
    try {
      data = JSON.parse(text);
    } catch {
      data = null;
    }
  }

  if (!res.ok) {
    const errObj = data as { message?: string; error?: string; code?: string } | null;
    const msg = errObj?.message || errObj?.error || `请求失败 (${res.status})`;
    throw new ApiError(msg, res.status, errObj?.code ?? 'http_error');
  }

  return data as T;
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
  doudizhu3: '三人斗地主',
  doudizhu4: '四人斗地主',
  junqi: '四国军棋',
};

export const GAME_SHORT_SEALS: Record<GameType, string> = {
  gomoku: '五子',
  xiangqi: '象棋',
  doudizhu3: '斗三',
  doudizhu4: '斗四',
  junqi: '军棋',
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

export function formatMsClock(ms: number | null | undefined): string {
  if (ms == null || ms < 0) return '--:--';
  const totalSecs = Math.ceil(ms / 1000);
  const mins = Math.floor(totalSecs / 60);
  const secs = totalSecs % 60;
  return `${String(mins).padStart(2, '0')}:${String(secs).padStart(2, '0')}`;
}
