//! What both directions share: where a transfer stands, keys, names. After rquickshare's channel.rs, hdl/mod.rs, hdl/info.rs and utils.rs.
use crate::securegcm::ukey2_client_init::CipherCommitment;
use anyhow::anyhow;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use bytes::Bytes;
use hkdf::Hkdf;
use p256::{elliptic_curve::rand_core::OsRng, PublicKey, SecretKey};
use rand::RngCore;
use sha2::Sha256;
use std::{collections::HashMap, fs::File, path::{Path, PathBuf}};
use tokio::{io::AsyncReadExt, net::TcpStream};

/// The connection ended as it should.
#[derive(Debug)]
pub enum AppError {
    NotAnError,
}
impl std::fmt::Display for AppError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("not an error")
    }
}

#[derive(Debug)]
pub enum ChannelAction {
    AcceptTransfer(PathBuf),
    RejectTransfer,
    CancelTransfer,
}
#[derive(Debug)]
pub struct ChannelMessage {
    pub state: State,
    pub meta: Option<TransferMetadata>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub enum State {
    #[default]
    Initial,
    ReceivedConnectionRequest,
    SentUkeyServerInit,
    SentUkeyClientInit,
    SentUkeyClientFinish,
    SentPairedKeyEncryption,
    ReceivedUkeyClientFinish,
    SentConnectionResponse,
    SentPairedKeyResult,
    SentIntroduction,
    ReceivedPairedKeyResult,
    WaitingForUserConsent,
    ReceivingFiles,
    SendingFiles,
    Rejected,
    Cancelled,
    Finished,
}

#[derive(Debug, Default)]
pub struct InnerState {
    pub id: String,
    pub server_seq: i32,
    pub client_seq: i32,
    pub encryption_done: bool,
    pub state: State,
    pub remote_device_info: Option<RemoteDeviceInfo>,
    pub pin_code: Option<String>,
    pub transfer_metadata: Option<TransferMetadata>,
    pub transferred_files: HashMap<i64, InternalFileInfo>,
    /// Files that arrived whole.
    pub saved: Vec<PathBuf>,
    pub cipher_commitment: Option<CipherCommitment>,
    pub private_key: Option<SecretKey>,
    pub public_key: Option<PublicKey>,
    pub server_init_data: Option<Vec<u8>>,
    pub client_init_msg_data: Option<Vec<u8>>,
    pub ukey_client_finish_msg_data: Option<Vec<u8>>,
    pub decrypt_key: Option<Vec<u8>>,
    pub recv_hmac_key: Option<Vec<u8>>,
    pub encrypt_key: Option<Vec<u8>>,
    pub send_hmac_key: Option<Vec<u8>>,
    pub text_payload: Option<TextPayloadInfo>,
    pub payload_buffers: HashMap<i64, Vec<u8>>,
}

#[derive(Debug, Clone)]
pub enum TextPayloadInfo {
    Url(i64),
    Text(i64),
    Wifi((i64, String)),
}
impl TextPayloadInfo {
    pub fn get_i64_value(&self) -> i64 {
        match self {
            Self::Url(v) | Self::Text(v) | Self::Wifi((v, _)) => *v,
        }
    }
}
#[derive(Debug, Clone)]
pub enum TextPayloadType {
    Url,
    Text,
    Wifi,
}

#[derive(Debug)]
pub struct InternalFileInfo {
    pub payload_id: i64,
    pub file_url: PathBuf,
    pub bytes_transferred: i64,
    pub total_size: i64,
    pub file: Option<File>,
}
#[derive(Debug, Clone, Default)]
pub struct TransferMetadata {
    pub id: String,
    pub source: Option<RemoteDeviceInfo>,
    pub pin_code: Option<String>,
    pub files: Option<Vec<String>>,
    pub text_type: Option<TextPayloadType>,
    pub text_description: Option<String>,
    pub text_payload: Option<String>,
    pub total_bytes: u64,
    pub ack_bytes: u64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DeviceType {
    Unknown = 0,
    Phone = 1,
    Tablet = 2,
    Laptop = 3,
}
impl DeviceType {
    pub fn from_raw_value(v: u8) -> Self {
        match v {
            1 => Self::Phone,
            2 => Self::Tablet,
            3 => Self::Laptop,
            _ => Self::Unknown,
        }
    }
}
#[derive(Debug, Clone)]
pub struct RemoteDeviceInfo {
    pub name: String,
    pub device_type: DeviceType,
}
impl RemoteDeviceInfo {
    /// Kind, sixteen bytes that mean nothing here, and the name with its length.
    pub fn serialize(&self) -> Vec<u8> {
        let mut end = self.name.len().min(120);
        while !self.name.is_char_boundary(end) {
            end -= 1;
        }
        let mut v = vec![(self.device_type as u8) << 1];
        v.extend(gen_random(16));
        v.push(end as u8);
        v.extend(&self.name.as_bytes()[..end]);
        v
    }
    pub fn to_mdns(&self) -> String {
        URL_SAFE_NO_PAD.encode(self.serialize())
    }
    /// None too when the device hides its name.
    pub fn from_mdns(s: &str) -> Option<Self> {
        let b = URL_SAFE_NO_PAD.decode(s.trim_end_matches('=')).ok()?;
        let name = b.get(18..18 + *b.get(17)? as usize)?;
        Some(Self { name: String::from_utf8(name.to_vec()).ok().filter(|n| !n.is_empty())?, device_type: Self::from_kind(b[0]) })
    }
    fn from_kind(b: u8) -> DeviceType {
        DeviceType::from_raw_value(b >> 1 & 7)
    }
}
/// The name in the network: what kind of connection, who, and the service.
pub fn mdns_name(id: [u8; 4]) -> String {
    let mut b = vec![0x23];
    b.extend(id);
    b.extend([0xFC, 0x9F, 0x5E, 0, 0]);
    URL_SAFE_NO_PAD.encode(b)
}

pub async fn stream_read_exact(s: &mut TcpStream, b: &mut [u8]) -> Result<(), anyhow::Error> {
    s.read_exact(b).await?;
    Ok(())
}
/// The four bytes before a frame. What came of them is kept when the wait is given up for something else.
#[derive(Debug, Default)]
pub struct Head([u8; 4], usize);
pub async fn read_head(s: &mut TcpStream, h: &mut Head) -> Result<[u8; 4], anyhow::Error> {
    while h.1 < 4 {
        let n = s.read(&mut h.0[h.1..]).await?;
        if n == 0 {
            return Err(anyhow!("The other device ended the connection"));
        }
        h.1 += n;
    }
    h.1 = 0;
    Ok(h.0)
}

pub fn gen_ecdsa_keypair() -> (SecretKey, PublicKey) {
    let k = SecretKey::random(&mut OsRng);
    let p = k.public_key();
    (k, p)
}
/// As a signed number: a zero in front when the first bit is set, and no other zeros.
pub fn encode_point(b: Bytes) -> Result<Vec<u8>, anyhow::Error> {
    let from = b.iter().position(|x| *x != 0).ok_or_else(|| anyhow!("not a point"))?;
    let mut v = if b[from] & 0x80 != 0 { vec![0] } else { vec![] };
    v.extend(&b[from..]);
    Ok(v)
}
pub fn hkdf_extract_expand(salt: &[u8], input: &[u8], info: &[u8], len: usize) -> Result<Vec<u8>, anyhow::Error> {
    let mut v = vec![0u8; len];
    Hkdf::<Sha256>::new(Some(salt), input).expand(info, &mut v).map_err(|e| anyhow!("HKDF: {e}"))?;
    Ok(v)
}
/// The code both devices show.
pub fn to_four_digit_string(b: &[u8]) -> String {
    let (mut hash, mut k) = (0i32, 1i32);
    for x in b {
        hash = (hash + *x as i8 as i32 * k) % 9973;
        k = k * 31 % 9973;
    }
    format!("{:04}", hash.abs())
}
pub fn gen_random(n: usize) -> Vec<u8> {
    let mut v = vec![0; n];
    rand::rng().fill_bytes(&mut v);
    v
}

/// The name of a file from elsewhere, as one that is only a name and that Windows takes.
pub fn safe_name(s: &str) -> String {
    let last = s.rsplit(['/', '\\']).next().unwrap_or_default();
    let bad = |c: char| c.is_control() || r#"<>:"|?*"#.contains(c) || matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    let s: String = last.chars().map(|c| if bad(c) { '_' } else { c }).collect();
    let mut s = s.trim().trim_end_matches(['.', ' ']).to_string();
    if s.chars().count() > 150 {
        // The end says what kind of file it is.
        let v: Vec<char> = s.chars().collect();
        s = v[..110].iter().chain(&v[v.len() - 40..]).collect();
    }
    let stem = s.split('.').next().unwrap_or_default().trim_end().to_uppercase();
    let numbered = |p: &str| stem.strip_prefix(p).is_some_and(|r| r.chars().count() == 1 && r.chars().all(|c| c.is_ascii_digit() || "¹²³".contains(c)));
    if s.is_empty() {
        "File".into()
    } else if ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"].contains(&stem.as_str()) || numbered("COM") || numbered("LPT") {
        format!("_{s}")
    } else {
        s
    }
}
/// A new file in `dir`; `a (2).txt` when there is an `a.txt`. Never one that was there.
pub fn create_new(dir: &Path, name: &str) -> Result<(File, PathBuf), anyhow::Error> {
    let p = Path::new(name);
    let (stem, ext) = (p.file_stem().unwrap_or_default().to_string_lossy(), p.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default());
    for i in 1..10_000 {
        let to = dir.join(if i == 1 { name.to_string() } else { format!("{stem} ({i}){ext}") });
        match File::options().write(true).create_new(true).open(&to) {
            Ok(f) => return Ok((f, to)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e.into()),
        }
    }
    Err(anyhow!("No free name in the folder"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names_stay_in_the_folder() {
        for (a, b) in [("a.jpg", "a.jpg"), ("../../x.exe", "x.exe"), (r"C:\Windows\y.dll", "y.dll"), ("..", "File"), ("a:b", "a_b"), ("nul.txt", "_nul.txt"), ("com1", "_com1"), ("company.txt", "company.txt"), ("a\u{202e}gpj.exe", "a_gpj.exe"), ("x. .", "x")] {
            assert_eq!(safe_name(a), b);
        }
    }
    #[test]
    fn the_name_goes_there_and_back() {
        let a = RemoteDeviceInfo { name: "Pixel é".into(), device_type: DeviceType::Phone };
        let b = RemoteDeviceInfo::from_mdns(&a.to_mdns()).unwrap();
        assert_eq!((b.name, b.device_type), (a.name, a.device_type));
        assert!(RemoteDeviceInfo::from_mdns("AAAA").is_none());
    }
}
