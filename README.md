# splice
devp2p sub-protocols client

it's very much work in progress.

We target the design like:
- spliced runs as a daemon and maintains connection to a node
- splice is a dump client that let's user send raw subprotocol messages or something more structured, example below:

```
$ splice eth get-block-bodies \
    --request-id 2 \
    0xabc 0x<def

# rlp pre-encoded payload
$ splice raw 0x12 0xabc123

# encode arguments via --rlp
$ splice raw 0x12 --rlp '[1, 2]'
```
