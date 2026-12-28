//! همان مقدار HTTP که یک صفحه و چند درخواست کوتاه لازم دارد.

use std::collections::HashMap;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::time::Duration;

const LONGEST_HEAD: u64 = 8 * 1024;
const LONGEST_BODY: usize = 4 * 1024;
const PATIENCE: Duration = Duration::from_secs(5);

pub struct Request {
    pub method: String,
    pub path: String,
    /// آنچه بعد از `?` آمده است.
    pub query: String,
    pub key: String,
    pub body: String,
}

impl Request {
    /// آنچه بعد از `?` آمده، نام به نام
    pub fn answers(&self) -> HashMap<&str, &str> {
        let parts = self.query.split('&');
        parts.filter_map(|part| part.split_once('=')).collect()
    }

    pub fn read(stream: &TcpStream) -> io::Result<Self> {
        stream.set_read_timeout(Some(PATIENCE))?;
        stream.set_write_timeout(Some(PATIENCE))?;
        let bad = || io::Error::from(io::ErrorKind::InvalidData);
        let mut reader = BufReader::new(stream);
        let mut head = (&mut reader).take(LONGEST_HEAD);
        let mut line = String::new();
        head.read_line(&mut line)?;
        let mut words = line.split_whitespace();
        let method = words.next().ok_or_else(bad)?.to_owned();
        let target = words.next().ok_or_else(bad)?;
        let (path, query) = target.split_once('?').unwrap_or((target, ""));
        let (path, query) = (path.to_owned(), query.to_owned());
        let (mut key, mut length) = (String::new(), 0);
        loop {
            line.clear();
            if head.read_line(&mut line)? == 0 {
                return Err(bad());
            }
            let Some((name, value)) = line.trim_end().split_once(':') else {
                break;
            };
            match name.to_ascii_lowercase().as_str() {
                "x-maka-key" => value.trim().clone_into(&mut key),
                "content-length" => length = value.trim().parse().map_err(|_| bad())?,
                _ => {}
            }
        }
        if length > LONGEST_BODY {
            return Err(bad());
        }
        let mut body = vec![0; length];
        reader.read_exact(&mut body)?;
        Ok(Self {
            method,
            path,
            query,
            key,
            body: String::from_utf8(body).map_err(|_| bad())?,
        })
    }
}

pub fn respond(mut stream: &TcpStream, status: u16, kind: &str, body: &[u8]) -> io::Result<()> {
    let reason = match status {
        200 => "OK",
        403 => "Forbidden",
        _ => "Not Found",
    };
    let cache = if kind.starts_with("font") {
        "max-age=604800"
    } else {
        "no-store"
    };
    let head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n\
         Cache-Control: {cache}\r\nConnection: close\r\nX-Content-Type-Options: nosniff\r\n\
         Referrer-Policy: no-referrer\r\nContent-Security-Policy: default-src 'none'; \
         style-src 'unsafe-inline'; script-src 'unsafe-inline'; font-src 'self'; \
         connect-src 'self'; img-src data:; media-src blob:; frame-ancestors 'none'\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes())?;
    stream.write_all(body)
}
