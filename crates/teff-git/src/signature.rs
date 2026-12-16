use crate::error::CommandDiagnostics;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignatureFormat {
    OpenPgp,
    X509,
    Ssh,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignatureStatus {
    Good,
    Bad,
    GoodUnknownValidity,
    GoodExpired,
    GoodExpiredKey,
    GoodRevokedKey,
    MissingKey,
    NoSignature,
    Unknown(char),
}

impl SignatureStatus {
    pub fn from_git_code(code: char) -> Self {
        match code {
            'G' => Self::Good,
            'B' => Self::Bad,
            'U' => Self::GoodUnknownValidity,
            'X' => Self::GoodExpired,
            'Y' => Self::GoodExpiredKey,
            'R' => Self::GoodRevokedKey,
            'E' => Self::MissingKey,
            'N' => Self::NoSignature,
            other => Self::Unknown(other),
        }
    }

    pub fn git_code(&self) -> char {
        match self {
            Self::Good => 'G',
            Self::Bad => 'B',
            Self::GoodUnknownValidity => 'U',
            Self::GoodExpired => 'X',
            Self::GoodExpiredKey => 'Y',
            Self::GoodRevokedKey => 'R',
            Self::MissingKey => 'E',
            Self::NoSignature => 'N',
            Self::Unknown(code) => *code,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitSignature {
    pub commit: String,
    pub format: Option<SignatureFormat>,
    pub status: SignatureStatus,
    pub signer: Option<String>,
    pub key: Option<String>,
    pub fingerprint: Option<String>,
    pub diagnostics: CommandDiagnostics,
}

impl CommitSignature {
    pub fn is_signed(&self) -> bool {
        self.format.is_some()
    }

    /// True only for a Git `%G?` status of `G`.
    ///
    /// Unknown validity (`U`), expired/revoked (`X`/`Y`/`R`), missing key
    /// (`E`), bad (`B`), and unsigned (`N`) signatures are not valid.
    pub fn is_valid(&self) -> bool {
        self.status == SignatureStatus::Good
    }
}

pub(crate) struct SignatureFields {
    pub commit: String,
    pub status: SignatureStatus,
    pub signer: Option<String>,
    pub key: Option<String>,
    pub fingerprint: Option<String>,
}

pub(crate) fn parse_signature_fields(output: &[u8]) -> Result<SignatureFields, String> {
    let output = output.strip_suffix(b"\n").unwrap_or(output);
    let output = output.strip_suffix(b"\r").unwrap_or(output);
    let parts: Vec<&[u8]> = output.splitn(5, |byte| *byte == 0).collect();
    if parts.len() != 5 {
        return Err(format!(
            "expected 5 NUL-separated signature fields, got {}",
            parts.len()
        ));
    }
    let commit = std::str::from_utf8(parts[0])
        .map_err(|_| "commit id is not UTF-8".to_owned())?
        .to_owned();
    if commit.is_empty() {
        return Err("empty commit id".to_owned());
    }
    let status_text =
        std::str::from_utf8(parts[1]).map_err(|_| "signature status is not UTF-8".to_owned())?;
    let mut chars = status_text.chars();
    let code = chars
        .next()
        .ok_or_else(|| "empty signature status".to_owned())?;
    if chars.next().is_some() {
        return Err(format!("multi-character signature status {status_text:?}"));
    }
    Ok(SignatureFields {
        commit,
        status: SignatureStatus::from_git_code(code),
        signer: optional_field(parts[2]),
        key: optional_field(parts[3]),
        fingerprint: optional_field(parts[4]),
    })
}

fn optional_field(bytes: &[u8]) -> Option<String> {
    if bytes.is_empty() {
        None
    } else {
        Some(String::from_utf8_lossy(bytes).into_owned())
    }
}

pub(crate) fn parse_signature_format(
    commit_object: &[u8],
) -> Result<Option<SignatureFormat>, String> {
    let mut lines = commit_object.split(|byte| *byte == b'\n');
    while let Some(line) = lines.next() {
        if line.is_empty() {
            break;
        }
        let first = line
            .strip_prefix(b"gpgsig ")
            .or_else(|| line.strip_prefix(b"gpgsig-sha256 "));
        let Some(first) = first else {
            continue;
        };
        let mut signature = Vec::from(first);
        for continuation in lines.by_ref() {
            if let Some(rest) = continuation.strip_prefix(b" ") {
                signature.push(b'\n');
                signature.extend_from_slice(rest);
            } else {
                break;
            }
        }
        return Ok(Some(detect_format(&signature)));
    }
    Ok(None)
}

fn detect_format(signature: &[u8]) -> SignatureFormat {
    if contains(signature, b"-----BEGIN SSH SIGNATURE-----") {
        SignatureFormat::Ssh
    } else if contains(signature, b"-----BEGIN PGP SIGNATURE-----") {
        SignatureFormat::OpenPgp
    } else if contains(signature, b"-----BEGIN SIGNED MESSAGE-----")
        || contains(signature, b"-----BEGIN CMS-----")
    {
        SignatureFormat::X509
    } else {
        SignatureFormat::Unknown
    }
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty()
        && haystack.len() >= needle.len()
        && haystack
            .windows(needle.len())
            .any(|window| window == needle)
}
