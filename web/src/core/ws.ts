import type {
  ClientMessage,
  ErrorPayload,
  GameEvent,
  RoomSnapshot,
  ServerMessage,
} from './types';

export type SocketStatus = 'connecting' | 'open' | 'reconnecting' | 'closed';

export interface RoomSocketOptions {
  roomId: string;
  spectate?: boolean;
  onSnapshot: (snapshot: RoomSnapshot) => void;
  onEvents?: (events: GameEvent[], snapshot: RoomSnapshot) => void;
  onError?: (err: ErrorPayload) => void;
  onStatusChange?: (status: SocketStatus) => void;
}

export class RoomSocket {
  private readonly opts: RoomSocketOptions;
  private ws: WebSocket | null = null;
  private disposed = false;
  private reconnectAttempt = 0;
  private reconnectTimer: number | null = null;
  private heartbeatTimer: number | null = null;
  private lastSeq = 0;
  private lastActivityAt = Date.now();

  constructor(opts: RoomSocketOptions) {
    this.opts = opts;
  }

  connect(): void {
    if (this.disposed) return;
    this.clearTimers();

    const prev = this.ws;
    this.ws = null;
    if (prev) {
      try {
        prev.close(1000, 'client_reconnect');
      } catch {
        // ignore
      }
    }

    const proto = window.location.protocol === 'https:' ? 'wss:' : 'ws:';
    const qs = this.opts.spectate ? '?mode=spectate' : '';
    const url = `${proto}//${window.location.host}/ws/rooms/${encodeURIComponent(this.opts.roomId)}${qs}`;

    this.opts.onStatusChange?.(this.reconnectAttempt === 0 ? 'connecting' : 'reconnecting');

    const ws = new WebSocket(url);
    this.ws = ws;

    ws.addEventListener('open', () => {
      if (this.disposed || this.ws !== ws) return;
      this.reconnectAttempt = 0;
      this.lastSeq = 0;
      this.lastActivityAt = Date.now();
      this.opts.onStatusChange?.('open');
      this.startHeartbeat();
    });

    ws.addEventListener('message', (ev) => {
      if (this.disposed || this.ws !== ws) return;
      this.lastActivityAt = Date.now();
      let msg: ServerMessage;
      try {
        msg = JSON.parse(String(ev.data)) as ServerMessage;
      } catch {
        // Ignore malformed frame
        return;
      }
      this.handleMessage(msg);
    });

    ws.addEventListener('close', () => {
      if (this.ws !== ws) return;
      this.ws = null;
      this.stopHeartbeat();
      if (this.disposed) {
        this.opts.onStatusChange?.('closed');
        return;
      }
      this.scheduleReconnect();
    });

    ws.addEventListener('error', () => {
      // Close event handles reconnect
    });
  }

  send(msg: ClientMessage): boolean {
    if (!this.ws || this.ws.readyState !== WebSocket.OPEN) {
      return false;
    }
    this.ws.send(JSON.stringify(msg));
    return true;
  }

  sendAction(action: unknown): boolean {
    return this.send({ type: 'action', payload: action });
  }

  dispose(): void {
    if (this.disposed) return;
    this.disposed = true;
    this.clearTimers();
    const prev = this.ws;
    this.ws = null;
    if (prev) {
      try {
        prev.close(1000, 'client_dispose');
      } catch {
        // ignore
      }
    }
    this.opts.onStatusChange?.('closed');
  }

  private handleMessage(msg: ServerMessage): void {
    switch (msg.type) {
      case 'snapshot': {
        this.lastSeq = msg.seq;
        this.opts.onSnapshot(msg.payload);
        break;
      }
      case 'event': {
        if (msg.seq < this.lastSeq) return;
        this.lastSeq = msg.seq;
        this.opts.onEvents?.(msg.payload.events, msg.payload.snapshot);
        this.opts.onSnapshot(msg.payload.snapshot);
        break;
      }
      case 'error': {
        this.opts.onError?.(msg.payload);
        break;
      }
      case 'pong': {
        break;
      }
    }
  }

  private startHeartbeat(): void {
    this.stopHeartbeat();
    this.heartbeatTimer = window.setInterval(() => {
      if (Date.now() - this.lastActivityAt > 55_000) {
        this.ws?.close(4000, 'heartbeat_timeout');
        return;
      }
      this.send({ type: 'ping' });
    }, 20000);
  }

  private stopHeartbeat(): void {
    if (this.heartbeatTimer !== null) {
      window.clearInterval(this.heartbeatTimer);
      this.heartbeatTimer = null;
    }
  }

  private scheduleReconnect(): void {
    if (this.disposed) return;
    this.opts.onStatusChange?.('reconnecting');
    const delay = Math.min(1000 * Math.pow(1.6, this.reconnectAttempt), 8000);
    this.reconnectAttempt += 1;
    this.reconnectTimer = window.setTimeout(() => {
      this.reconnectTimer = null;
      this.connect();
    }, delay);
  }

  private clearTimers(): void {
    this.stopHeartbeat();
    if (this.reconnectTimer !== null) {
      window.clearTimeout(this.reconnectTimer);
      this.reconnectTimer = null;
    }
  }
}
