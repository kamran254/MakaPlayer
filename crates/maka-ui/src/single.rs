//! یک نسخهٔ در حال اجرا برای هر کاربر.
//!
//! وقتی ویندوز برنامه را دوباره با یک فایل اجرا می‌کند، نسخهٔ دوم مسیرها را به
//! نسخهٔ اول می‌دهد و بسته می‌شود تا تنظیم «باز کردن فایل جدید» درست اعمال شود.

use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::sync::mpsc::{self, Sender};
use std::thread;
use std::time::Duration;

use interprocess::local_socket::{
    GenericFilePath, GenericNamespaced, Listener, ListenerOptions, Name, Stream, prelude::*,
};

/// پیام بزرگ‌تر از این، خراب یا نامربوط است.
const MAX_MESSAGE: u32 = 1 << 20;
const ACK: u8 = 1;

pub enum Instance {
    /// مسیرها به نسخهٔ در حال اجرا رسید؛ این نسخه باید بسته شود.
    Delivered,
    /// این نسخهٔ اصلی است.
    Primary(Listener),
    /// ارتباط بین نسخه‌ها ممکن نشد؛ برنامه مستقل اجرا می‌شود.
    Standalone,
}

fn socket_name() -> io::Result<Name<'static>> {
    let user: String = std::env::var("USERNAME")
        .or_else(|_| std::env::var("USER"))
        .unwrap_or_default()
        .bytes()
        .map(|b| format!("{b:02x}"))
        .collect();
    let name = format!("maka-player-{user}.sock");
    if GenericNamespaced::is_supported() {
        name.to_ns_name::<GenericNamespaced>()
    } else {
        std::env::temp_dir()
            .join(name)
            .to_fs_name::<GenericFilePath>()
    }
}

pub fn start(files: &[PathBuf]) -> Instance {
    let Ok(name) = socket_name() else {
        return Instance::Standalone;
    };
    // دو نسخه که هم‌زمان اجرا شوند ممکن است هر دو اتصال را ناموفق ببینند؛
    // فقط یکی شنونده می‌شود و دیگری در تلاش بعدی وصل می‌شود.
    // نسخه‌ای که در حال بسته شدن است پاسخ نمی‌دهد؛ تا رفتنش صبر می‌شود تا فایل گم نشود.
    for _ in 0..60 {
        if let Ok(mut stream) = Stream::connect(name.clone())
            && send(&mut stream, files).is_ok()
        {
            return Instance::Delivered;
        }
        if let Ok(listener) = ListenerOptions::new().name(name.clone()).create_sync() {
            return Instance::Primary(listener);
        }
        thread::sleep(Duration::from_millis(50));
    }
    Instance::Standalone
}

/// گوش دادن در یک نخ جدا؛ `on_open` از همان نخ صدا زده می‌شود.
///
/// `on_open` پس از باز شدن فایل‌ها باید به فرستندهٔ همراهش پیام بدهد. بدون این پیام،
/// نسخهٔ دوم می‌فهمد که فایلش باز نشده است.
pub fn listen(listener: Listener, on_open: impl Fn(Vec<PathBuf>, Sender<()>) + Send + 'static) {
    thread::spawn(move || {
        for stream in listener.incoming() {
            let handled = stream.and_then(|mut stream| {
                let files = receive(&mut stream)?;
                let (done, opened) = mpsc::channel();
                on_open(files, done);
                opened.recv().map_err(io::Error::other)?;
                acknowledge(&mut stream)
            });
            if let Err(e) = handled {
                eprintln!("open request: {e}");
            }
        }
    });
}

fn send(stream: &mut (impl Read + Write), files: &[PathBuf]) -> io::Result<()> {
    let message = files
        .iter()
        .filter_map(|f| f.to_str())
        .collect::<Vec<_>>()
        .join("\0");
    let length = u32::try_from(message.len()).map_err(io::Error::other)?;
    stream.write_all(&length.to_le_bytes())?;
    stream.write_all(message.as_bytes())?;
    stream.flush()?;
    let mut ack = [0];
    stream.read_exact(&mut ack)
}

fn acknowledge(stream: &mut impl Write) -> io::Result<()> {
    stream.write_all(&[ACK])?;
    stream.flush()
}

fn receive(stream: &mut impl Read) -> io::Result<Vec<PathBuf>> {
    let mut length = [0; 4];
    stream.read_exact(&mut length)?;
    let length = u32::from_le_bytes(length);
    if length > MAX_MESSAGE {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "too long"));
    }
    let mut message = vec![0; length as usize];
    stream.read_exact(&mut message)?;
    let message = String::from_utf8(message).map_err(io::Error::other)?;
    Ok(message
        .split('\0')
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    /// خواندن و نوشتن جدا، مثل دو سر یک اتصال.
    struct Duplex(Cursor<Vec<u8>>, Vec<u8>);

    impl Read for Duplex {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            self.0.read(buf)
        }
    }

    impl Write for Duplex {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.1.write(buf)
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn round_trip(files: &[PathBuf]) -> Vec<PathBuf> {
        let mut client = Duplex(Cursor::new(vec![ACK]), Vec::new());
        send(&mut client, files).unwrap();
        let mut server = Duplex(Cursor::new(client.1), Vec::new());
        let received = receive(&mut server).unwrap();
        acknowledge(&mut server).unwrap();
        assert_eq!(server.1, [ACK]);
        received
    }

    #[test]
    fn persian_paths_survive_the_trip() {
        let files = [
            PathBuf::from("D:\\سریال\\قسمت 2.mp4"),
            PathBuf::from("D:\\b.mkv"),
        ];
        assert_eq!(round_trip(&files), files);
    }

    #[test]
    fn launching_without_a_file_sends_an_empty_request() {
        assert_eq!(round_trip(&[]), Vec::<PathBuf>::new());
    }

    #[test]
    fn oversized_and_truncated_messages_are_rejected() {
        let huge = (MAX_MESSAGE + 1).to_le_bytes().to_vec();
        assert!(receive(&mut Duplex(Cursor::new(huge), Vec::new())).is_err());
        let short = vec![10, 0, 0, 0, b'a'];
        assert!(receive(&mut Duplex(Cursor::new(short), Vec::new())).is_err());
    }
}
