# xmip-core-transport-ethercat

EtherCAT (Ethernet for Control Automation Technology, IEC 61158 Type 12) over raw Ethernet: one object in a slave's dictionary, an index and a subindex on one station, is one Stream. A Receive Location reads it by an upload through the slave's mailbox in CoE (CANopen over EtherCAT); a Send Location writes it by a download, a Stream larger than one mailbox traveling as an initiate and segments. Datagrams carry command, index, address, length and working counter, several to a frame; the SDO (service data object) in the mailbox is the canopen technology's. A technology of [xmip-core-transport](https://github.com/xmip-io/xmip-core-transport).

The link is the ethernet technology's (`ethernet::open_link`), under EtherType `0x88a4`: a Location's address names it, `loopback` for the in-process link or an interface's raw socket on Linux. The root's service test proves a Send Location on a virtual Ethernet pair whose far end is a ring of this crate's slaves (`Slave`, `Segment`); a slave says when nothing waits in its transmit mailbox (`Slave::idle`), so a ring at the far end of a wire knows a download is answered whole.

A Send Location downloads to the object its `station`, `index` and `subindex` settings name: it sends to the empty target (`transport::destination::OWN`), read through `transport::destination::named`. A target naming another still wins, `ethercat://<link>/0x1002/0x2000/1` or a bare `0x1002/0x2000/1` (ADR-0064, amendment 2026-11-10), its `0x` numbers read by `codec::hex::prefixed_number` in [xmip-core-library-codec](https://github.com/xmip-io/xmip-core-library-codec), which refuses a sign. The origin URI names the link, the station and the object, `ethercat://<link>/0x1001/0x2000/0`, and a receive carries the station address to the identity gates (`ETHERCAT_STATION_ADDRESS`).

## Acknowledgement

A receive is a CoE upload of the object through the slave's mailbox, which
consumes nothing at the slave. Its verdict therefore has nothing to tell the
slave, whichever it is: a receive cycle that did not complete loses nothing,
and the next upload reads the object again. The object's bytes arrive whole.

## Security

- **The wire.** The host's, both ways: the Ethernet segment the ring is wired to.
- **What it presents.** Nothing. A Location naming a `secret` is refused as the node starts.
- **Not spoken yet.** Nothing: EtherCAT's standard defines no protection of the wire and no proof of who the master is (open problem 278).

## The declaration

`src/declaration.rs` declares the settings below and the scheme `ethercat`, which `Configured` reads; the crate builds with its `declaration` feature alone, as the capability's guide says: [The declaration](https://github.com/xmip-io/xmip-core-transport/blob/main/doc/adding-a-transport.md#the-declaration). The `index` and `subindex` settings and the object a Stream travels as, `STREAM_OBJECT`, are the canopen technology's declaration's, taken from there; the code reads `STREAM_OBJECT` and `TIMEOUT` from the declaration. It is the same on every operating system, those without the kernel's raw socket included.

| setting | side | default | what it sets |
| --- | --- | --- | --- |
| `source` | both | required | the MAC (media access control) address the master sends from |
| `station` | both | required | the slave's configured station address |
| `index` | both | `0x2000` | the object's index in the slave's dictionary |
| `subindex` | both | `0` | the object's subindex under its index |
| `timeout` | both | 1 second | how long a silent ring or mailbox is waited on |

## Verification

The included workflow is manual-only and calls the versioned shared workflow at
`xmip-io/.github@v1`.
