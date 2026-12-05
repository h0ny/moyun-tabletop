import type { GameEvent, RoomSnapshot, Seat } from '../core/types';

export interface GameRendererContext {
  sendAction: (action: unknown) => void;
  getSeatName: (seat: Seat) => string;
}

export interface GameRenderer {
  update(snapshot: RoomSnapshot, events?: GameEvent[]): void;
  destroy(): void;
}
