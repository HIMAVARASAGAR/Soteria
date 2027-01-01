use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::Path;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
#[cfg(unix)]
use tokio::net::UnixStream;

pub const FRAME_KIND_JSON: u8 = 0x01;
pub const MAX_FRAME_LEN: usize = 16 * 1024 * 1024;
pub const PROTOCOL_MAJOR: u32 = 1;
pub const PROTOCOL_MINOR: u32 = 0;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RpcRequest {
    #[serde(default = "jsonrpc_version")]
    pub jsonrpc: String,
    #[serde(default)]
    pub id: Option<Value>,
    pub method: String,
    #[serde(default)]
    pub params: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RpcResponse {
    pub jsonrpc: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<RpcError>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RpcNotification {
    pub jsonrpc: String,
    pub method: String,
    pub params: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RpcError {
    pub code: i32,
    pub message: String,
}

fn jsonrpc_version() -> String {
    "2.0".to_string()
}

impl RpcResponse {
    pub fn ok(id: Option<Value>, result: Value) -> Self {
        Self {
            jsonrpc: jsonrpc_version(),
            id,
            result: Some(result),
            error: None,
        }
    }

    pub fn err(id: Option<Value>, code: i32, message: impl Into<String>) -> Self {
        Self {
            jsonrpc: jsonrpc_version(),
            id,
            result: None,
            error: Some(RpcError {
                code,
                message: message.into(),
            }),
        }
    }
}

pub async fn write_json_frame<W: AsyncWrite + Unpin, T: Serialize>(
    writer: &mut W,
    msg: &T,
) -> Result<()> {
    let body = serde_json::to_vec(msg).context("serialize JSON-RPC message")?;
    let total_len = body
        .len()
        .checked_add(1)
        .filter(|&n| n <= MAX_FRAME_LEN)
        .ok_or_else(|| anyhow::anyhow!("frame exceeds max size"))?;
    let mut header = [0u8; 5];
    header[..4].copy_from_slice(&(total_len as u32).to_be_bytes());
    header[4] = FRAME_KIND_JSON;
    writer.write_all(&header).await?;
    writer.write_all(&body).await?;
    writer.flush().await?;
    Ok(())
}

pub async fn read_json_frame<R: AsyncRead + Unpin>(reader: &mut R) -> Result<Option<Value>> {
    let mut header = [0u8; 5];
    match reader.read_exact(&mut header).await {
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e.into()),
    }
    let total_len = u32::from_be_bytes([header[0], header[1], header[2], header[3]]) as usize;
    if !(1..=MAX_FRAME_LEN).contains(&total_len) {
        bail!("invalid frame length: {total_len}");
    }
    if header[4] != FRAME_KIND_JSON {
        bail!("unsupported frame kind: {}", header[4]);
    }
    let mut payload = vec![0u8; total_len - 1];
    reader.read_exact(&mut payload).await?;
    let val: Value = serde_json::from_slice(&payload).context("parse JSON-RPC payload")?;
    Ok(Some(val))
}

#[cfg(unix)]
pub fn ensure_secure_socket_dir(dir: &Path) -> Result<()> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};

    if dir.exists() {
        let meta = std::fs::symlink_metadata(dir)
            .with_context(|| format!("inspect socket dir {}", dir.display()))?;
        if meta.file_type().is_symlink() || !meta.is_dir() {
            bail!("socket dir `{}` must be a real directory", dir.display());
        }
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
        let refreshed = std::fs::symlink_metadata(dir)?;
        if refreshed.mode() & 0o077 != 0 {
            bail!("socket dir `{}` permissions are too broad", dir.display());
        }
    } else {
        let mut builder = std::fs::DirBuilder::new();
        builder.recursive(true).mode(0o700);
        builder
            .create(dir)
            .with_context(|| format!("create socket dir {}", dir.display()))?;
    }
    Ok(())
}

#[cfg(target_os = "macos")]
pub fn verify_peer_connection(stream: &UnixStream, enforce_team_id: bool) -> Result<()> {
    use std::ffi::CStr;
    use std::os::fd::AsRawFd;

    unsafe extern "C" {
        fn soteria_verify_uds_peer(
            fd: std::ffi::c_int,
            enforce_team_id: std::ffi::c_int,
            err_buf: *mut std::ffi::c_char,
            err_cap: std::ffi::c_int,
        ) -> std::ffi::c_int;
    }

    let mut err = [0i8; 256];
    let rc = unsafe {
        soteria_verify_uds_peer(
            stream.as_raw_fd(),
            i32::from(enforce_team_id),
            err.as_mut_ptr(),
            err.len() as std::ffi::c_int,
        )
    };
    if rc != 0 {
        let msg = unsafe { CStr::from_ptr(err.as_ptr()) }
            .to_string_lossy()
            .into_owned();
        bail!("UDS peer verification failed: {msg}");
    }
    Ok(())
}

#[cfg(all(unix, not(target_os = "macos")))]
pub fn verify_peer_connection(stream: &UnixStream, _enforce_team_id: bool) -> Result<()> {
    let cred = stream.peer_cred()?;
    if cred.uid() != unsafe { libc::geteuid() } {
        bail!("UDS peer UID mismatch");
    }
    Ok(())
}

/// Returns the deterministic per-user Windows Named Pipe endpoint for `soteria daemon`.
#[cfg(any(windows, test))]
pub fn default_windows_pipe_name() -> String {
    let raw_user = std::env::var("USERNAME")
        .or_else(|_| std::env::var("USER"))
        .unwrap_or_else(|_| "default".into());
    let safe_user: String = raw_user
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    format!(r"\\.\pipe\soteria-{safe_user}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_pipe_name_uses_expected_prefix() {
        let name = default_windows_pipe_name();
        assert!(name.starts_with(r"\\.\pipe\soteria-"));
        assert!(!name.contains(' '));
    }
}

#[cfg(windows)]
pub fn ensure_secure_socket_dir(dir: &Path) -> Result<()> {
    if !dir.exists() {
        std::fs::create_dir_all(dir)
            .with_context(|| format!("create daemon dir {}", dir.display()))?;
    }
    Ok(())
}
