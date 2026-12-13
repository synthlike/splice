# splice

Talk to Ethereum execution clients (Geth, Reth, Nethermind, Besu) over devp2p without running a node. splice keeps an RLPx session open, shows decoded traffic as it happens and sends structured, hand-crafted or malformed frames.

```sh
splice-cli connect "$ENODE"
splice-cli eth get-block-headers --request-id 1 --origin 0 --amount 1
```

Use it for security research, protocol audits and differential testing against local nodes or nodes you are authorized to test.

## Install

With [Rust and Cargo](https://rustup.rs/) installed, build both binaries from the repository root.

```sh
git clone https://github.com/synthlike/splice.git
cd splice
cargo install --locked --path splice-daemon
cargo install --locked --path splice-cli
splice-cli --help
```

To run without installing, replace `splice-daemon` with `cargo run -p splice-daemon` and `splice-cli` with `cargo run -p splice-cli --`.

## Features

- `splice-daemon` holds the session. It runs the TCP and ECIES handshake, negotiates `Hello` capabilities (`eth/68` and `eth/69` by default), handles Snappy framing and answers `Ping` with `Pong`.
- The daemon keeps peers from dropping you. It mirrors the peer's `eth` `Status` and answers `GetBlockHeaders`, `GetBlockBodies`, `GetPooledTransactions` and `GetReceipts` with empty responses (`[request_id, []]`). Disable either with `--no-eth-status` or `--no-auto-reply`.
- `splice-cli watch` prints every incoming and outgoing frame as decoded RLP, or as hex with `--hex`.
- `splice-cli` sends typed `p2p` and `eth` messages, builds arbitrary RLP with the `--rlp` DSL, encodes offline with `--dry-run` and breaks transport rules with `--no-snappy` and `--raw-frame`.
- `docker-compose.yml` starts local Geth and Reth nodes bound to `127.0.0.1` with discovery disabled.

## Usage

The quickest way to try splice is the bundled Docker lab.

### 1. Start local target nodes

Launch isolated Geth (`127.0.0.1:30303`, RPC `:8545`) and Reth (`127.0.0.1:30304`, RPC `:8546`) containers:

```sh
docker compose up -d
```

Grab Geth's `enode://` URL (use port `8546` for Reth):

```sh
ENODE=$(curl -s -X POST http://127.0.0.1:8545 \
  -H 'Content-Type: application/json' \
  -d '{"jsonrpc":"2.0","method":"admin_nodeInfo","params":[],"id":1}' | jq -r '.result.enode')
echo "$ENODE"
```

### 2. Start the daemon (Terminal 1)

```sh
RUST_LOG=info splice-daemon
```

### 3. Watch live P2P traffic (Terminal 2)

```sh
splice-cli watch
```

### 4. Connect and send messages (Terminal 3)

```sh
# Connect (negotiates eth/68 & eth/69, mirrors Status, and auto-replies to eth requests)
splice-cli connect "$ENODE"

# Check negotiated protocol versions and message ID offsets
splice-cli status

# Request the genesis block header
splice-cli eth get-block-headers --request-id 1 --origin 0 --amount 1
```

In Terminal 2 (`watch`), you'll see the decoded exchange in real time:

```text
>> OUT eth:GetBlockHeaders (0x13) (7 bytes): [0x01, [0x, 0x01, 0x, 0x]]
<< IN  eth:BlockHeaders (0x14) (551 bytes): [0x01, [[..., "Sepolia, Athens, Attica, Greece!", ...]]]
>> OUT p2p:Ping (0x02) (1 bytes): []
<< IN  p2p:Pong (0x03) (1 bytes): []
```

When you're done:

```sh
splice-cli disconnect
docker compose down
```

## Crafting & mutating packets

```sh
# Custom capabilities or manual handshake control
splice-cli connect --cap eth/69,snap/1 --no-eth-status --no-auto-reply "$ENODE"

# Inspect encoded RLP offline without connecting (--dry-run)
splice-cli eth get-block-bodies --request-id 2 0x<hash> --dry-run

# Build arbitrary RLP payloads with --rlp DSL (resolves subprotocol offset automatically)
splice-cli raw --proto eth 0x03 --rlp '[999, [0, 999999999, 0, 0]]'
splice-cli raw --proto eth 0x05 --rlp '[2, ["0xabcd", "0xdead"]]'

# Send raw pre-encoded hex bytes
splice-cli raw 0x15 0xc502c382abcd

# Transport-layer mutations (bypass Snappy or send raw ECIES frames)
splice-cli raw 0x15 0xdeadbeef --no-snappy
splice-cli raw 0x00 0xff000000 --raw-frame

# Disconnect with a specific devp2p reason name or code
splice-cli disconnect useless-peer
```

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

- `splice-daemon` maintains the RLPx session, keepalive, `Status` mirroring and request replies, and broadcasts events over IPC.
- `splice-cli` controls the daemon, watches traffic and crafts structured or malformed messages.
- `splice-core` holds the `p2p` and `eth` message types, capability offset negotiation, the RLP DSL and IPC framing.

## Related tools

splice works at the network layer. The other Senses tools work on contracts.

- [slurp](https://github.com/synthlike/slurp) ingests historical calldata.
- [sift](https://github.com/synthlike/sift) extracts and looks up Solidity function selectors.
- [scent](https://github.com/synthlike/scent) disassembles and analyzes EVM bytecode.
- [skim](https://github.com/synthlike/skim) maps EVM functions to storage slots.

## Development

The test suite includes unit tests in `splice-core` and full end-to-end RLPx/ECIES integration tests in `splice-daemon` against an in-process mock Ethereum peer.

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test --locked
```

## License

[MIT](LICENSE)
