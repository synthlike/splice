# splice

Ethereum devp2p / RLPx security testing toolkit (client-server).

## Architecture

- **`splice-daemon`** — maintains an active RLPx/ECIES session to a target Ethereum node (handles `Hello` handshake, capability negotiation, Snappy compression, `Ping`/`Pong` keepalive, optional `eth` `Status` auto-mirroring, and live traffic streaming over Unix IPC at `/tmp/splice.ipc`).
- **`splice-cli`** — thin CLI client for sending structured `p2p` / `eth/68` messages or crafting raw / malformed frames by hand.
- **`splice-core`** — shared RLP protocol types, capability offset negotiation, RLP DSL encoder/formatter, and IPC framing.

## Quick start

1. Start the daemon (terminal 1):

```bash
RUST_LOG=info cargo run -p splice-daemon
```

2. Watch live incoming/outgoing frames (terminal 2):

```bash
cargo run -p splice-cli -- watch
```

3. Connect to a target node and send messages (terminal 3):

```bash
# Connect (negotiates eth/68 and mirrors peer's eth Status by default)
cargo run -p splice-cli -- connect enode://<pubkey>@127.0.0.1:30303

# Check session status and negotiated offsets
cargo run -p splice-cli -- status

# Send structured eth/68 messages
cargo run -p splice-cli -- eth get-block-headers --request-id 1 --origin 0 --amount 5
cargo run -p splice-cli -- eth get-block-bodies --request-id 2 0x<hash1> 0x<hash2>

# Inspect encoded payload without sending (--dry-run)
cargo run -p splice-cli -- eth get-block-bodies --request-id 2 0x<hash> --dry-run

# Send raw pre-encoded hex payload
cargo run -p splice-cli -- raw 0x15 0xc502c382abcd

# Build RLP payload by hand using --rlp DSL (with automatic subprotocol offset)
cargo run -p splice-cli -- raw --proto eth 0x05 --rlp '[2, ["0xabcd", "0xdead"]]'

# Transport-layer mutation flags (for security testing)
cargo run -p splice-cli -- raw 0x15 0xdeadbeef --no-snappy
cargo run -p splice-cli -- raw 0x00 0xff000000 --raw-frame

# Disconnect cleanly (or with a specific devp2p reason)
cargo run -p splice-cli -- disconnect useless-peer
```

## Tests

```bash
cargo test
```
