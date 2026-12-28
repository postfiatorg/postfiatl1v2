use super::VaultBridgeRouteReport;
use postfiat_types::PfUsdcBeaconFinalityStateV1;
use std::io;

impl VaultBridgeRouteReport {
    pub(crate) fn select_beacon_anchor(
        states: &[PfUsdcBeaconFinalityStateV1],
        profile_hash: &str,
        route_epoch: u64,
    ) -> io::Result<Option<PfUsdcBeaconFinalityStateV1>> {
        let mut matches = states.iter().filter(|state| {
            state.route_profile_hash == profile_hash && state.route_epoch == route_epoch
        });
        let anchor = matches.next();
        if matches.next().is_some() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "duplicate beacon anchor key",
            ));
        }
        if let Some(anchor) = anchor {
            anchor
                .validate()
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        }
        Ok(anchor.cloned())
    }
}


