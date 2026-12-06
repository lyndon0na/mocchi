use librqbit_core::hash_id::Id20;

/// Called after the BitTorrent handshake and after the BEP-10 extended handshake.
///
/// Returning an error drops the peer connection. The default implementation
/// accepts every peer, so applications that do not configure a filter keep the
/// original behavior.
pub trait PeerFilter: Send + Sync + 'static {
    fn check_handshake(&self, _peer_id: &Id20, _info_hash: &Id20) -> Result<(), &'static str> {
        Ok(())
    }

    fn check_extended_handshake(
        &self,
        _peer_id: &Id20,
        _info_hash: &Id20,
        _client_name: Option<&[u8]>,
    ) -> Result<(), &'static str> {
        Ok(())
    }
}
