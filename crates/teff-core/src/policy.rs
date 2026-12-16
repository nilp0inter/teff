use crate::ids::VersionId;
use std::fmt;

/// Policies deliberately refused until an explicit decision is made.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum UnsettledPolicy {
    PartialOverlapApplication,
    OpposedVerdicts { version: VersionId },
    CleanupVersusReply,
    RecoveryPolicy,
    MissingCommonBaseProvenance,
}

impl fmt::Display for UnsettledPolicy {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PartialOverlapApplication => {
                formatter.write_str("partial or nested overlap application is unsettled")
            }
            Self::OpposedVerdicts { version } => {
                write!(
                    formatter,
                    "opposed verdicts on version {version} are unsettled"
                )
            }
            Self::CleanupVersusReply => {
                formatter.write_str("publication cleanup versus concurrent reply is unsettled")
            }
            Self::RecoveryPolicy => formatter
                .write_str("explicit recovery authorization and rewrite policy is unsettled"),
            Self::MissingCommonBaseProvenance => {
                formatter.write_str("common-base and independence provenance are required")
            }
        }
    }
}
