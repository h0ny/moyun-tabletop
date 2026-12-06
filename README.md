<div align="center">
  <img src="web/public/brand/moyun-logo-horizontal.svg" alt="墨韵棋社 Logo" width="240" />
  <p><strong>局域网私密水墨棋牌平台</strong> · 单二进制 Rust 服务端 + Blender 3D 大厅 + 2.5D 水墨牌桌</p>
</div>

无需公网、无需订阅、不依赖第三方平台。一台主机启动单个 Rust 二进制（或 Docker 容器），局域网内好友用浏览器打开即可注册入座、实时观战、断线暂停保护（默认 3 分钟，建房可调）与刷新回座。

![墨韵棋社 3D 水墨大厅与实时房间进度](docs/screenshots/lobby-3d.png)

## 核心特性

- **七套服务端权威规则引擎**：规则全部在 Rust 服务端校验与推进，前端仅发操作意图与渲染快照，杜绝两端规则不一致。
- **严格的多视角隐藏信息隔离**：支持建房开启/关闭观战；观战者实时接收走子、战况、手牌剩余张数与倒计时，暗子与未公开手牌由服务端 `Game::view(Viewer)` 物理裁剪，绝不下发给对手或观战者。
- **SQLite 开箱即用，PostgreSQL 无缝切换**：默认内置零配置 SQLite（WAL 模式，`data/game.db`）；只需设置 `DATABASE_URL=postgres://...` 即自动切换 PostgreSQL 与对应迁移脚本，无需改代码或重编译。
- **Blender 3D 大厅 + 2.5D 水墨牌桌**：Blender 5.3 程序化建模导出轻量化 GLB（合计 449 KB），Three.js 渲染悬浮宣纸画卷与墨韵粒子；牌桌采用高可读性 SVG + CSS 2.5D + GSAP 动效，兼顾桌面与移动端帧率。
- **断线保护与统一计时**：对局中掉线自动暂停并保留座位（默认 3 分钟，建房可配置 1–15 分钟，也支持服务端环境变量调整），刷新页面凭 `httpOnly` 签名 Cookie 直接归位；所有游戏均支持房主自定义步时、包干或加秒。

## 支持游戏与详细规则文档

点击各游戏名称查看完整规则、权威标准说明与实景对局截图：

| 游戏 | 人数 | 权威规则基准 | 详细文档与截图 |
|---|---|---|---|
| **五子棋** | 2 人 | 《中国五子棋竞赛规则（2025 版）》自由规则 | [docs/games/gomoku.md](docs/games/gomoku.md) |
| **中国象棋** | 2 人 | 《世界象棋规则（WXF 2018）》完整棋例 | [docs/games/xiangqi.md](docs/games/xiangqi.md) |
| **国际象棋** | 2 人 | FIDE 标准规则（含易位、过路兵、升变、逼和与三次重复） | [docs/games/chess.md](docs/games/chess.md) |
| **三人 / 四人斗地主** | 3 人 / 4 人 | 2016 竞技二打一国标 / 腾讯 QQ 两副牌 `rule90` | [docs/games/doudizhu.md](docs/games/doudizhu.md) |
| **双人 / 四国军棋** | 2 人 / 4 人 | 60 点 1v1 暗棋 / 129 点 2v2 暗棋（支持右键敌子可视化备注） | [docs/games/junqi.md](docs/games/junqi.md) |

<table>
  <tr>
    <td><img src="docs/screenshots/game-gomoku.png" alt="五子棋 2.5D 对局" /><br/><sub>五子棋 · 15×15 水墨落子</sub></td>
    <td><img src="docs/screenshots/game-xiangqi.png" alt="中国象棋 2.5D 对局" /><br/><sub>中国象棋 · WXF 2018 合法落点</sub></td>
  </tr>
  <tr>
    <td><img src="docs/screenshots/game-chess.png" alt="国际象棋 2.5D 对局" /><br/><sub>国际象棋 · FIDE 8×8 水墨棋盘</sub></td>
    <td><img src="docs/screenshots/game-doudizhu.png" alt="斗地主 2.5D 对局" /><br/><sub>斗地主 · 扇形手牌与底牌亮明</sub></td>
  </tr>
  <tr>
    <td><img src="docs/screenshots/game-junqi2-tags.png" alt="双人军棋与右键可视化备注" /><br/><sub>双人军棋 · 山界对阵与右键暗子备注</sub></td>
    <td><img src="docs/screenshots/game-junqi-player.png" alt="四国军棋玩家视角" /><br/><sub>四国军棋 · 玩家暗棋隔离视角</sub></td>
  </tr>
</table>

> [!TIP]
> 四国军棋同局**玩家视角 vs 观战视角**暗子隔离实景对比见 [docs/games/junqi.md](docs/games/junqi.md)。

## 一键启动（本机环境）

前置要求：Rust（`cargo`）、Node.js ≥ 20（`npm`）。

```bash
git clone <repo-url> && cd game-saas
./scripts/start.sh
```

脚本会自动检查并构建 `web/dist` 与 Rust Release 二进制，随后启动服务并打印本机与局域网访问地址：

```text
  本机访问:   http://127.0.0.1:3000
  局域网访问: http://192.168.x.x:3000
  数据库后端: sqlite
```

常用参数：

```bash
# 强制重新编译前端与后端后再启动
./scripts/start.sh --rebuild

# 指定端口或无缝切换至 PostgreSQL
./scripts/start.sh --port 8080 --postgres "postgres://moyun:pass@127.0.0.1:5432/game_saas"
```

> [!NOTE]
> 局域网联机时，macOS 首次启动请允许入站连接，Windows 请在防火墙放行 TCP `3000` 端口。如开启了代理虚拟网卡（如 `198.18.x.x`），局域网好友请直接连接本机 Wi-Fi IP + `:3000`。

## Docker 一键运行

### 方式一：SQLite 模式（推荐单机/局域网，零外置依赖）

数据持久化在宿主机 `./data`（含 `game.db` 与 Cookie 签名密钥 `secret.key`）：

```bash
docker compose --profile sqlite up -d --build
```

### 方式二：无缝启用 PostgreSQL 16

```bash
docker compose --profile postgres up -d --build
```

停止并清理容器：

```bash
docker compose --profile sqlite --profile postgres down
```

## 环境变量说明

| 变量 | 默认值 | 说明 |
|---|---|---|
| `HOST` | `0.0.0.0` | 服务端监听地址 |
| `PORT` | `3000` | 服务端监听端口 |
| `DATA_DIR` | `data` | 存放 SQLite 数据库与 `secret.key` |
| `DATABASE_URL` | `sqlite://data/game.db?mode=rwc` | 改为 `postgres://...` 即自动切换 PostgreSQL 与对应迁移 |
| `WEB_DIST_DIR` | `web/dist` | 静态前端构建目录 |
| `RECONNECT_GRACE_SECS` | `180` | 断线回座默认暂停秒数（10–1800，建房时可单独覆盖） |
| `COOKIE_SECURE` | `false` | 是否为会话 Cookie 开启 `Secure`（HTTPS 部署请设为 `true`，本地局域网 HTTP 保持 `false`） |
| `TRUST_PROXY` | `false` | 是否信任反代透传的 `X-Forwarded-For` 作为限流客户端 IP（仅当确认流量必经受信任反代时设为 `true`） |

## 测试与静态检查（并行加速）

项目固化了全栈并行检查脚本 [`scripts/check.sh`](scripts/check.sh)（也可直接 `make check`），同时并行运行 3 条独立检查通道：

```bash
./scripts/check.sh
```

- **Rust 全量测试（`--features fast-test-hash`）**：94 项单元测试 + 29 项后端/鉴权/观战/复盘/协议契约与安全回归集成测试（测试专用轻量化 Argon2 参数，生产构建始终保持完整 Argon2id，使全套多账号集成测试耗时控制在数秒内）。
- **Rust 严格 Clippy**：独立 `target-clippy` 缓存避免与测试争抢构建锁，开启 `--all-targets --all-features --locked -- -D warnings`。
- **前端校验与打包**：TypeScript 严格类型检查、`web/scripts/lint-all.mjs`（禁裸原生 `<select>`、强制 `color-scheme: light`、禁 `core/games` 中显式 `any` 与残留 `console.log`、GLB 体积预算 ≤ 800 KB、文档图片链接完整性校验）与 Vite 生产构建。

## 重新生成 Blender 3D 资产（可选）

3D 模型已预构建并保存在 `web/public/models/`。如需使用 Blender 5.3 重新雕刻导出：

```bash
/Applications/Blender.app/Contents/MacOS/Blender --background --python blender/build_assets.py
```

## 目录结构

```text
game-saas/
├── Dockerfile                  # 三阶段生产镜像（Node + Rust + Debian slim）
├── docker-compose.yml          # SQLite 与 PostgreSQL 16 独立 profile 编排
├── Makefile                    # start / check / test / lint / docker-* 快捷入口
├── scripts/
│   ├── start.sh                # 一键构建并启动
│   └── check.sh                # 三通道并行测试 + Lint + 构建门禁
├── blender/                    # Blender 5.3 程序化 3D 资产脚本
├── docs/
│   ├── games/                  # 四类棋牌详细规则与多视角说明
│   └── screenshots/            # 平台实景高清截图
├── server/                     # Rust + Axum + SQLx (SQLite / PostgreSQL)
│   ├── migrations/{sqlite,postgres}/
│   ├── src/{auth,db,games,room}/
│   └── tests/{integration_backend,replay_recording,spectator_perspectives,wire_contract_parity}.rs
└── web/                        # 多页面 HTML + TypeScript + Vite + Three.js + GSAP
    ├── public/{brand,models}/
    ├── scripts/lint-all.mjs
    └── src/{core,games,lobby3d,styles,ui}/
```
