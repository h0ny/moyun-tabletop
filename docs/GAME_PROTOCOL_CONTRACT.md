# Game Protocol & JSON Contract (Shared Between Rust Engine & Web Frontend)

All WebSocket messages follow `server/src/protocol.rs`:
- Client -> Server: `{ "type": "ready" | "start" | "leave" | "switch_seat" | "rematch" | "action" | "ping", "payload"?: ... }`
- Server -> Client:
  - `{ "type": "snapshot", "seq": u64, "payload": RoomSnapshot }`
  - `{ "type": "event", "seq": u64, "payload": { "events": GameEvent[], "snapshot": RoomSnapshot } }`
  - `{ "type": "error", "payload": { "code": string, "message": string } }`
  - `{ "type": "pong" }`

HTTP Endpoints:
- `GET  /healthz` -> `{ "ok": true, "db": "sqlite" | "postgres" }`
- `POST /api/auth/register` -> `{ "username", "password" }` -> sets signed httpOnly cookie + returns `{ "user": { "id", "username" } }`
- `POST /api/auth/login` -> `{ "username", "password" }` -> sets signed httpOnly cookie + returns `{ "user": { "id", "username" } }`
- `POST /api/auth/logout` -> clears cookie
- `GET  /api/auth/me` -> `{ "user": { "id", "username" } | null }`
- `GET  /api/rooms` -> `{ "rooms": RoomSummary[] }`
- `POST /api/rooms` -> `CreateRoomRequest` -> `{ "room": RoomSummary }`
- `POST /api/rooms/:id/join` -> `{ "room": RoomSummary, "seat": usize }`
- `POST /api/rooms/:id/spectate` -> `{ "room": RoomSummary }`
- `GET  /ws/rooms/:id` -> WebSocket upgrade (requires valid signed session cookie; query `?mode=spectate` optional if not seated)

---

## 1. Gomoku (`gomoku`)
Actions (`#[serde(tag = "action", rename_all = "snake_case")]`):
- `{ "action": "place", "row": 0..14, "col": 0..14 }`
- `{ "action": "pass" }`
- `{ "action": "resign" }`
- `{ "action": "offer_draw" }`
- `{ "action": "respond_draw", "accept": bool }`

View:
```json
{
  "board": [[null, 0, 1]],
  "current_turn": 0,
  "last_move": { "row": 7, "col": 7, "seat": 0 },
  "winning_line": [[7, 7], [7, 8], [7, 9], [7, 10], [7, 11]],
  "move_count": 1,
  "draw_offer_from": null,
  "phase": "playing",
  "outcome": null
}
```

## 2. Xiangqi (`xiangqi`, WXF 2018)
Coordinates: `row: 0..=9` (0 = Black back rank, 9 = Red back rank), `col: 0..=8` (left to right from Red's view). Seat 0 = Red, Seat 1 = Black.
Actions:
- `{ "action": "move", "from": [r, c], "to": [r, c] }`
- `{ "action": "resign" }`
- `{ "action": "offer_draw" }`
- `{ "action": "respond_draw", "accept": bool }`

View:
```json
{
  "board": [[{ "side": "black", "kind": "chariot" }, null]],
  "current_turn": 0,
  "in_check": null,
  "last_move": { "from": [9, 1], "to": [7, 2], "captured": null },
  "legal_moves": [{ "from": [9, 1], "to": [7, 2] }],
  "halfmove_clock": 0,
  "move_count": 1,
  "draw_offer_from": null,
  "wxf_notice": null,
  "phase": "playing",
  "outcome": null
}
```
Piece kinds: `"general" | "advisor" | "elephant" | "horse" | "chariot" | "cannon" | "soldier"`.

## 3. Doudizhu 3p (`doudizhu3`) & 4p (`doudizhu4`)
Card: `{ "id": u8, "rank": 3..=17, "suit": "spade"|"heart"|"club"|"diamond"|"joker_small"|"joker_big" }`
(`11=J, 12=Q, 13=K, 14=A, 15=2, 16=SmallJoker, 17=BigJoker`).
Actions:
- `{ "action": "bid", "score": 0 | 1 | 2 | 3 }`
- `{ "action": "double", "double": bool }`
- `{ "action": "play", "card_ids": [u8] }`
- `{ "action": "pass" }`

View (HIDDEN INFO RULE: `my_hand` is ONLY the viewer's own cards or `null` for spectator; `revealed_hands` is `null` until `phase == "finished"`):
```json
{
  "variant": "doudizhu3",
  "stage": "bidding",
  "current_turn": 0,
  "my_seat": 0,
  "my_hand": [{ "id": 0, "rank": 3, "suit": "spade" }],
  "hand_counts": [17, 17, 17],
  "landlord": null,
  "highest_bid": 0,
  "bids": [null, null, null],
  "doubled": [null, null, null],
  "kitty": null,
  "last_play": null,
  "table_plays": [null, null, null],
  "can_pass": false,
  "multiplier": 1,
  "bomb_count": 0,
  "revealed_hands": null,
  "phase": "setup",
  "outcome": null
}
```

## 4. Junqi (`junqi`, Tencent QQ 4-Player 2v2 Dark Chess)
129 nodes:
- `0..30`: Seat 0 (South), `id = seat * 30 + row * 5 + col` (`row 0` = frontline, `row 5` = backline, `col 0..5` left-to-right facing center).
- `30..60`: Seat 1 (East, counter-clockwise next).
- `60..90`: Seat 2 (North, ally of Seat 0).
- `90..120`: Seat 3 (West, ally of Seat 1).
- `120..129`: Central 3x3 Palace (`120 + pr * 3 + pc`, `pr 0..3` North-to-South, `pc 0..3` West-to-East).
Teams: `{0, 2}` vs `{1, 3}`. Turn order: counter-clockwise `0 -> 1 -> 2 -> 3`.

Piece kinds: `"flag"|"mine"|"bomb"|"commander"|"corps"|"division"|"brigade"|"regiment"|"battalion"|"company"|"platoon"|"engineer"`.
Actions:
- `{ "action": "swap_setup", "node_a": u16, "node_b": u16 }`
- `{ "action": "load_preset", "preset": "standard"|"defensive"|"aggressive" }`
- `{ "action": "confirm_setup" }`
- `{ "action": "move", "from": u16, "to": u16 }`
- `{ "action": "skip" }`
- `{ "action": "surrender" }`
- `{ "action": "offer_draw" }`
- `{ "action": "respond_draw", "accept": bool }`

View (HIDDEN INFO RULE: `pieces[i].kind` is `null` unless `piece.seat == my_seat` OR `piece.revealed == true` OR `phase == "finished"`):
```json
{
  "stage": "setup",
  "my_seat": 0,
  "current_turn": null,
  "setup_ready": [false, false, false, false],
  "eliminated": [false, false, false, false],
  "timeouts": [0, 0, 0, 0],
  "commander_dead": [false, false, false, false],
  "pieces": [{ "node_id": 0, "seat": 0, "kind": "engineer", "revealed": false }],
  "legal_targets": [],
  "last_battle": null,
  "no_capture_plies": 0,
  "total_plies": 0,
  "draw_offer_from": null,
  "phase": "setup",
  "outcome": null
}
```
