# splice

**An interactive Ethereum devp2p / RLPx security testing toolkit.**

`splice` lets you connect to Ethereum execution clients (Geth, Reth, Nethermind, Besu, …) at the P2P layer, keep a live RLPx/ECIES session open, watch decoded traffic in real time, and inject structured, hand-crafted, or intentionally malformed frames — without having to build or sync a full Ethereum node.

> Built for security research, protocol auditing, and differential testing in local or authorized environments.

## What it does

- **Persistent RLPx / ECIES session (`splice-daemon`)** — handles TCP + ECIES handshake, `Hello` capability negotiation (`eth/68` and `eth/69` by default), Snappy framing, and `Ping`/`Pong` keepalive in the background.
- **Zero-boilerplate session survival** — automatically mirrors the peer's `eth` `Status` message and replies to incoming `eth` requests (`GetBlockHeaders`, `GetBlockBodies`, `GetPooledTransactions`, `GetReceipts`) with valid empty responses `[request_id, []]` so peers don't drop you while you test. Both can be disabled (`--no-eth-status`, `--no-auto-reply`) for full manual control.
- **Live traffic inspector (`splice-cli watch`)** — streams every incoming and outgoing frame over Unix IPC (`/tmp/splice.ipc`), pretty-printing RLP structures (or raw `--hex`).
- **Structured & raw packet crafting** — send typed `p2p` / `eth` messages, build arbitrary RLP payloads with a JSON-like `--rlp` DSL, inspect encodings offline with `--dry-run`, or break transport invariants with `--no-snappy` and `--raw-frame`.
- **Isolated local lab (`docker-compose.yml`)** — spin up local Geth and Reth nodes bound to `127.0.0.1` with discovery disabled for safe, reproducible testing.

## Architecture

```text
  splice-cli (connect / eth / p2p / raw / watch)
        │
        │  Unix IPC (/tmp/splice.ipc)
        ▼
  splice-daemon (Manager + PeerSession)
        │
        │  TCP / ECIES / RLPx / Snappy
        ▼
  Target Ethereum Node (Geth, Reth, …)
```

- **`splice-daemon`** — maintains the active RLPx/ECIES session, handles keepalive, optional `Status` auto-mirroring and request auto-replies, and broadcasts live events over IPC.
- **`splice-cli`** — thin CLI client for controlling the daemon, watching traffic, and crafting structured or malformed messages.
- **`splice-core`** — shared RLP protocol types (`p2p`, `eth`), devp2p capability offset negotiation, RLP DSL encoder/formatter, and IPC framing.

## Quick start (with the local Docker lab)

### 1. Start local target nodes

Launch isolated Geth (`127.0.0.1:30303`, RPC `:8545`) and Reth (`127.0.0.1:30304`, RPC `:8546`) containers:

```bash
docker compose up -d
```

Grab Geth's `enode://` URL (use port `8546` for Reth):

```bash
ENODE=$(curl -s -X POST http://127.0.0.1:8545 \
  -H 'Content-Type: application/json' \
  -d '{"jsonrpc":"2.0","method":"admin_nodeInfo","params":[],"id":1}' | jq -r '.result.enode')
echo "$ENODE"
```

### 2. Start the daemon (Terminal 1)

```bash
RUST_LOG=info cargo run -p splice-daemon
```

### 3. Watch live P2P traffic (Terminal 2)

```bash
cargo run -p splice-cli -- watch
```

### 4. Connect and send messages (Terminal 3)

```bash
# Connect (negotiates eth/68 & eth/69, mirrors Status, and auto-replies to eth requests)
cargo run -p splice-cli -- connect "$ENODE"

# Check negotiated protocol versions and message ID offsets
cargo run -p splice-cli -- status

# Request the genesis block header
cargo run -p splice-cli -- eth get-block-headers --request-id 1 --origin 0 --amount 1
```

In Terminal 2 (`watch`), you'll see the decoded exchange in real time:

```text
>> OUT eth:GetBlockHeaders (0x13) (7 bytes): [0x01, [0x, 0x01, 0x, 0x]]
<< IN  eth:BlockHeaders (0x14) (551 bytes): [0x01, [[..., "Sepolia, Athens, Attica, Greece!", ...]]]
>> OUT p2p:Ping (0x02) (1 bytes): []
<< IN  p2p:Pong (0x03) (1 bytes): []
```

When you're done:

```bash
cargo run -p splice-cli -- disconnect
docker compose down
```

## Crafting & mutating packets

```bash
# Custom capabilities or manual handshake control
cargo run -p splice-cli -- connect --cap eth/69,snap/1 --no-eth-status --no-auto-reply "$ENODE"

# Inspect encoded RLP offline without connecting (--dry-run)
cargo run -p splice-cli -- eth get-block-bodies --request-id 2 0x<hash> --dry-run

# Build arbitrary RLP payloads with --rlp DSL (resolves subprotocol offset automatically)
cargo run -p splice-cli -- raw --proto eth 0x03 --rlp '[999, [0, 999999999, 0, 0]]'
cargo run -p splice-cli -- raw --proto eth 0x05 --rlp '[2, ["0xabcd", "0xdead"]]'

# Send raw pre-encoded hex bytes
cargo run -p splice-cli -- raw 0x15 0xc502c382abcd

# Transport-layer mutations (bypass Snappy or send raw ECIES frames)
cargo run -p splice-cli -- raw 0x15 0xdeadbeef --no-snappy
cargo run -p splice-cli -- raw 0x00 0xff000000 --raw-frame

# Disconnect with a specific devp2p reason name or code
cargo run -p splice-cli -- disconnect useless-peer
```

## Tests

The test suite includes unit tests in `splice-core` and full end-to-end RLPx/ECIES integration tests in `splice-daemon` against an in-process mock Ethereum peer:

```bash
cargo test
```
