# 墨韵棋社 · 局域网棋牌平台

单二进制 Rust 后端 + 静态多页面 TypeScript/Vite 前端，面向局域网好友私密对弈：注册登录、创建/加入房间、实时观战、断线 60 秒自动暂停与重连回座。

- **风格**：水墨宣纸（大厅 Blender 5.3 雕刻资产 + Three.js 3D 墨韵卷轴场景；牌桌 2.5D SVG + CSS + GSAP 动效）。
- **数据存储**：默认内置 **SQLite**（零配置，`data/game.db`），通过统一 `Storage` 抽象与双套迁移脚本，设置 `DATABASE_URL=postgres://...` 即可**无缝切换至 PostgreSQL**（无需改代码或重编译）。
- **权威规则**：五套棋牌引擎全部运行于服务端 Rust，前端仅发送意图与渲染服务端快照；暗子与手牌由 `Game::view(Viewer)` 严格过滤，观战者与对手绝不收到隐藏信息。

## 支持游戏与权威规则版本

| 游戏 | 人数 | 权威依据 | 计时默认 | 掉线超时（60s） |
|---|---|---|---|---|
| **五子棋** (`gomoku`) | 2 人 | 中国五子棋竞赛规则（2025 版）自由规则（15×15，无禁手，五连/长连胜） | 不限时（可选包干/每步） | 掉线方判负 |
| **中国象棋** (`xiangqi`) | 2 人 | 世界象棋规则（WXF 2018）完整棋例（将/杀/捉/真假根/第 4 次循环判和/100 着自然限着/困毙判负） | 不限时（可选包干/每步） | 掉线方判负 |
| **三人斗地主** (`doudizhu3`) | 3 人 | 国家体育总局《竞技二打一扑克竞赛规则》（2016）：54 张、叫分、加倍/再加倍、春天/反春、官方零和计分 | 不限时（可选每步） | 本局作废回等待 |
| **四人斗地主** (`doudizhu4`) | 4 人 | 腾讯 QQ 游戏《四人斗地主(两副牌)》（rule90 + rule210）：108 张、8 张亮底、天王炸弹、4–8 张炸弹、禁三带一/四带二 | 不限时（可选每步） | 本局作废回等待 |
| **四国军棋** (`junqi`) | 4 人 (2v2) | 腾讯 QQ 游戏《四国军棋》暗棋（129 点精确铁路网与弧线、布阵、行营安全区、工兵拐弯、司令阵亡亮军旗） | 布阵 120s，每步 30s（5 次超时出局） | 掉线方出局，队友继续 |

## 快速构建与运行

前置环境：Rust（`cargo`）、Node.js ≥ 20（`npm`）。

```bash
# 1. 构建前端静态资源 -> web/dist
cd web
npm ci
npm run build
npm run lint:ui

# 2. 构建并运行 Rust 服务端
cd ../server
cargo build --release
cd ..
./server/target/release/game-server
```

启动后终端会打印本机与局域网访问地址，例如：

```text
  本机访问:   http://127.0.0.1:3000
  局域网访问: http://192.168.1.42:3000
  数据库后端: sqlite
```

同一局域网下的朋友直接用浏览器打开局域网地址即可游玩。

### 防火墙提示

- **macOS**：首次运行如弹出入站连接提示，点击「允许」。
- **Windows**：在 Windows Defender 防火墙中放行 TCP `3000` 端口。

## 环境变量与数据库切换（SQLite ⇄ PostgreSQL）

| 变量 | 默认值 | 说明 |
|---|---|---|
| `HOST` | `0.0.0.0` | 监听地址 |
| `PORT` | `3000` | 监听端口 |
| `DATA_DIR` | `data` | 存放默认 SQLite 文件与 Cookie 签名密钥 `secret.key` |
| `DATABASE_URL` | `sqlite://data/game.db?mode=rwc` | 数据库连接串；改为 `postgres://user:pass@host:5432/dbname` 自动启用 PostgreSQL 与对应迁移 |
| `WEB_DIST_DIR` | `web/dist` | 静态前端目录 |

### 备份与迁移

- SQLite 模式下备份 `data/game.db` 与 `data/secret.key` 即可保留全部账号与会话签名密钥。
- 切换 PostgreSQL 时只需预先创建目标库并配置 `DATABASE_URL=postgres://...`，服务启动时会自动执行 `server/migrations/postgres/0001_init.sql`。

## 重新生成 Blender 3D 资产（可选）

3D 模型已预构建并提交在 `web/public/models/`（`ink_scroll_board.glb` + `scholar_pieces.glb`，总计 < 450 KB）。如需使用 Blender 5.3 重新雕刻导出：

```bash
/Applications/Blender.app/Contents/MacOS/Blender --background --python blender/build_assets.py
```

## 测试与验证

```bash
# Rust 全量单元测试 + 后端/WS 集成测试
cd server && cargo test && cargo clippy --all-targets

# 前端类型检查、打包与 UI 护栏校验（禁止裸原生 <select>）
cd web && npm run build && npm run lint:ui
```

## 项目结构

```text
game-saas/
├── docs/                       # 设计文档与前后端协议契约
├── blender/                    # Blender 5.3 程序化 3D 建模与材质脚本
├── server/                     # Rust + Axum + SQLx (SQLite/PostgreSQL) 服务端
│   ├── migrations/{sqlite,postgres}/
│   ├── src/{db,auth,room,games}/
│   └── tests/
└── web/                        # 静态多页面 HTML + TypeScript + Vite 前端
    ├── public/models/          # Blender 导出的轻量化 GLB 3D 资产
    └── src/{core,styles,ui,lobby3d,games}/
```
