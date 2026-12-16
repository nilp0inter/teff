use crate::document::Document;

/// Highest-applicable check status for one file or a whole invocation.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub enum CheckStatus {
    Ok,
    Invalid,
    Unreadable,
}

impl CheckStatus {
    pub const fn rank(self) -> u8 {
        match self {
            Self::Ok => 0,
            Self::Invalid => 1,
            Self::Unreadable => 2,
        }
    }

    pub fn max(self, other: Self) -> Self {
        if self.rank() >= other.rank() {
            self
        } else {
            other
        }
    }
}

/// Abstract CI input; reading files is outside this crate.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CheckInput {
    Unreadable,
    Readable(Document),
}

/// File status: validity fails both modes; desync alone fails only strict mode.
pub fn file_status(document: &Document, strict: bool) -> CheckStatus {
    if !document.valid() || (strict && document.has_stale()) {
        CheckStatus::Invalid
    } else {
        CheckStatus::Ok
    }
}

pub fn item_status(input: &CheckInput, strict: bool) -> CheckStatus {
    match input {
        CheckInput::Unreadable => CheckStatus::Unreadable,
        CheckInput::Readable(document) => file_status(document, strict),
    }
}

/// Fold statuses by maximum severity; empty fold is Ok (matching the model).
pub fn aggregate_status<I>(statuses: I) -> CheckStatus
where
    I: IntoIterator<Item = CheckStatus>,
{
    statuses.into_iter().fold(CheckStatus::Ok, CheckStatus::max)
}

/// CI invocation: no inputs is unreadable, otherwise aggregate all item statuses.
pub fn ci_status(inputs: &[CheckInput], strict: bool) -> CheckStatus {
    if inputs.is_empty() {
        CheckStatus::Unreadable
    } else {
        aggregate_status(inputs.iter().map(|input| item_status(input, strict)))
    }
}
