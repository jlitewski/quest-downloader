//! Cliente WebSocket mínimo (solo texto) para DevTools/CDP y WebDriver BiDi.

use std::io::{Read, Write};
use std::net::TcpStream;

use crate::error::{QdError, QdResult};
use crate::lang::m;

/// Clasifica un error de E/S de socket: los timeouts no deben abortar una
/// espera de login, pero conservan su tipo para poder distinguirlos.
fn io_error(source: std::io::Error) -> QdError {
    if matches!(
        source.kind(),
        std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
    ) {
        QdError::timeout("WebSocket")
    } else {
        QdError::transport("WebSocket", source)
    }
}

pub(crate) struct Ws {
    pub(crate) stream: TcpStream,
}

impl Ws {
    pub(crate) fn connect(host: &str, port: u16, path: &str) -> QdResult<Self> {
        use std::collections::hash_map::DefaultHasher;
        let key = {
            use std::hash::{Hash, Hasher};
            let mut h = DefaultHasher::new();
            std::time::SystemTime::now().hash(&mut h);
            base64_key(h.finish())
        };
        let mut stream = TcpStream::connect((host, port)).map_err(io_error)?;
        let req = format!(
            "GET {path} HTTP/1.1\r\nHost: {host}:{port}\r\nUpgrade: websocket\r\n\
             Connection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n"
        );
        stream.write_all(req.as_bytes()).map_err(io_error)?;
        let mut resp = vec![0u8; 4096];
        let mut got = 0usize;
        loop {
            let n = stream.read(&mut resp[got..]).map_err(io_error)?;
            if n == 0 {
                return Err(QdError::protocol(m(
                    &crate::cur_lang(),
                    "Las DevTools de Edge no respondieron.",
                    "Edge DevTools did not respond.",
                )));
            }
            got += n;
            if end_of_headers(&resp[..got]) {
                break;
            }
        }
        let head = String::from_utf8_lossy(&resp[..got]);
        if !head.lines().next().unwrap_or("").contains(" 101 ") {
            return Err(QdError::protocol(m(
                &crate::cur_lang(),
                "Las DevTools de Edge rechazaron la conexión.",
                "Edge DevTools rejected the connection.",
            )));
        }
        Ok(Self { stream })
    }

    pub(crate) fn send_text(&mut self, text: &str) -> QdResult<()> {
        let data = text.as_bytes();
        let mut frame = vec![0x81u8];
        // Máscara obligatoria del cliente.
        let mask = [
            (data.len() as u8).wrapping_mul(31).wrapping_add(17),
            0x5A,
            0xA5,
            0x3C,
        ];
        if data.len() < 126 {
            frame.push(0x80 | data.len() as u8);
        } else if data.len() < 65536 {
            frame.push(0x80 | 126);
            frame.extend_from_slice(&(data.len() as u16).to_be_bytes());
        } else {
            frame.push(0x80 | 127);
            frame.extend_from_slice(&(data.len() as u64).to_be_bytes());
        }
        frame.extend_from_slice(&mask);
        frame.extend(data.iter().enumerate().map(|(i, b)| b ^ mask[i % 4]));
        self.stream.write_all(&frame).map_err(io_error)
    }

    pub(crate) fn recv_text(&mut self) -> QdResult<String> {
        let mut out = vec![];
        loop {
            let (fin, opcode, payload) = self.recv_frame()?;
            match opcode {
                0x8 => {
                    return Err(QdError::Closed {
                        before_finish: true,
                    });
                }
                0x9 => {
                    // pong
                    let mut pong = vec![0x8Au8, payload.len() as u8];
                    pong.extend_from_slice(&payload);
                    self.stream.write_all(&pong).map_err(io_error)?;
                    continue;
                }
                0x1 | 0x0 | 0xA => {
                    out.extend_from_slice(&payload);
                }
                _ => {}
            }
            if fin {
                break;
            }
        }
        String::from_utf8(out).map_err(|_| {
            QdError::protocol(m(
                &crate::cur_lang(),
                "Respuesta inválida.",
                "Invalid response.",
            ))
        })
    }

    fn rd(&mut self, n: usize) -> QdResult<Vec<u8>> {
        let mut buf = vec![0u8; n];
        let mut got = 0;
        while got < n {
            match self.stream.read(&mut buf[got..]) {
                Ok(0) => {
                    return Err(QdError::Closed {
                        before_finish: false,
                    })
                }
                Ok(k) => got += k,
                Err(e) => return Err(io_error(e)),
            }
        }
        Ok(buf)
    }

    fn recv_frame(&mut self) -> QdResult<(bool, u8, Vec<u8>)> {
        let h = self.rd(2)?;
        let fin = h[0] & 0x80 != 0;
        let opcode = h[0] & 0x0F;
        let mut len = (h[1] & 0x7F) as u64;
        if len == 126 {
            len = u16::from_be_bytes(
                self.rd(2)?[..]
                    .try_into()
                    .map_err(|_| QdError::protocol("frame"))?,
            ) as u64;
        } else if len == 127 {
            len = u64::from_be_bytes(
                self.rd(8)?[..]
                    .try_into()
                    .map_err(|_| QdError::protocol("frame"))?,
            );
        }
        let mask = if h[1] & 0x80 != 0 {
            Some(self.rd(4)?)
        } else {
            None
        };
        let mut payload = self.rd(len as usize)?;
        if let Some(m) = mask {
            for (i, b) in payload.iter_mut().enumerate() {
                *b ^= m[i % 4];
            }
        }
        Ok((fin, opcode, payload))
    }
}

fn base64_key(n: u64) -> String {
    const B: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let bytes = n.to_be_bytes();
    let mut out = String::new();
    for c in bytes.chunks(3) {
        let mut v = 0u32;
        for b in c {
            v = (v << 8) | *b as u32;
        }
        v <<= 8 * (3 - c.len());
        for i in 0..4 {
            if i <= c.len() {
                out.push(B[((v >> (18 - 6 * i)) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

fn end_of_headers(buf: &[u8]) -> bool {
    buf.windows(4).any(|w| w == b"\r\n\r\n")
}
