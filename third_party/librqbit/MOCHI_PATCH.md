# Mocchi patch

This is `librqbit` 9.1.0 with a small local patch:

- add the `PeerFilter` trait;
- call it after the BitTorrent handshake and after the BEP-10 extended
  handshake;
- expose it through `SessionOptions::peer_filter`.

`mocchi-bt` uses this hook for its configurable peer ID / client name blacklist.
The default is `None`, which preserves upstream behavior.
