//! Serial ports, for USB DMX interfaces: termios on macOS and Linux (with
//! the OS's own call for a speed termios has no constant for, such as
//! DMX's 250000), the comm API on Windows. Writing only: nothing is read.
//!
//! A write, and waiting for one to go out, gives up after about a second
//! with `TimedOut` rather than waiting for good: a cable that stops taking
//! bytes (flow control, a hub that hung) would otherwise hold its thread
//! forever, and the interface could never be opened again.

use std::io;

/// A serial port, as the OS names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PortInfo {
    /// What [`Serial::open`] takes.
    pub path: String,
    /// What to show.
    pub label: String,
}

/// Serial ports a USB DMX interface could be on, sorted by label.
pub fn ports() -> Vec<PortInfo> {
    let mut ports = imp::ports();
    ports.sort_by(|a, b| a.label.cmp(&b.label).then_with(|| a.path.cmp(&b.path)));
    ports
}

/// An open serial port. Dropping it closes the port.
pub struct Serial(imp::Port);

impl Serial {
    /// 8 data bits, no parity, one or two stop bits, raw (no echo, no line
    /// discipline, no flow control), at `baud`, which may be non-standard (250000).
    pub fn open(path: &str, baud: u32, two_stop_bits: bool) -> io::Result<Self> {
        if baud == 0 {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "baud rate of 0"));
        }
        imp::Port::open(path, baud, two_stop_bits).map(Self)
    }

    /// Write all of `data`, or give up with `TimedOut` (see the module).
    pub fn write_all(&mut self, data: &[u8]) -> io::Result<()> {
        self.0.write_all(data)
    }

    /// Wait until everything written has gone out, or give up.
    pub fn drain(&mut self) -> io::Result<()> {
        self.0.drain()
    }

    /// Hold the line in break (on) or release it.
    pub fn set_break(&mut self, on: bool) -> io::Result<()> {
        self.0.set_break(on)
    }
}

/// The label of a macOS callout device's name in /dev, if it's one a DMX
/// interface could be: "cu.usbserial-EN123456" is "usbserial-EN123456".
#[cfg(any(target_os = "macos", test))]
fn cu_label(name: &str) -> Option<&str> {
    let label = name.strip_prefix("cu.")?;
    let builtin = ["Bluetooth-Incoming-Port", "debug-console"];
    (!label.is_empty() && !builtin.contains(&label)).then_some(label)
}

/// Linux USB serial devices (names in /dev), labelled by the
/// /dev/serial/by-id link pointing at each when there is one, else by name.
/// `links` are (link name, link target) pairs, the target as read, usually
/// "../../ttyUSB0".
#[cfg(any(target_os = "linux", test))]
fn label_by_id(devices: &[String], links: &[(String, String)]) -> Vec<PortInfo> {
    devices
        .iter()
        .map(|device| {
            let label = links
                .iter()
                .filter(|(_, target)| target.rsplit('/').next() == Some(device.as_str()))
                .map(|(link, _)| link)
                .min()
                .unwrap_or(device);
            PortInfo { path: format!("/dev/{device}"), label: label.clone() }
        })
        .collect()
}

#[cfg(unix)]
mod unix {
    use std::ffi::CString;
    use std::io;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
    use std::time::{Duration, Instant};

    /// How long a write, or waiting for one to go out, may go without the
    /// port taking anything before it is given up on. A DMX frame takes
    /// 23 ms on the wire.
    pub const STUCK: Duration = Duration::from_secs(1);

    fn stuck() -> io::Error {
        io::Error::new(io::ErrorKind::TimedOut, "the port has taken nothing for a second")
    }

    /// Retry a call returning -1 on error while it's interrupted.
    pub fn check<T: Copy + PartialEq + From<i8>>(mut call: impl FnMut() -> T) -> io::Result<T> {
        loop {
            let r = call();
            if r != T::from(-1) {
                return Ok(r);
            }
            let e = io::Error::last_os_error();
            if e.kind() != io::ErrorKind::Interrupted {
                return Err(e);
            }
        }
    }

    /// Open read-write, not as the controlling terminal, without waiting
    /// for carrier. Left non-blocking, so a write that cannot go on waits
    /// in `poll`, which has a timeout, and never in `write`, which has none.
    pub fn open(path: &str) -> io::Result<OwnedFd> {
        let c = CString::new(path).map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "path has a NUL"))?;
        let fd = check(|| unsafe { libc::open(c.as_ptr(), libc::O_RDWR | libc::O_NOCTTY | libc::O_NONBLOCK) })?;
        Ok(unsafe { OwnedFd::from_raw_fd(fd) })
    }

    /// Raw, 8N1 or 8N2, no flow control, at `speed` (a termios constant).
    pub fn configure(fd: RawFd, speed: libc::speed_t, two_stop_bits: bool) -> io::Result<()> {
        let mut t: libc::termios = unsafe { std::mem::zeroed() };
        check(|| unsafe { libc::tcgetattr(fd, &mut t) })?;
        unsafe { libc::cfmakeraw(&mut t) };
        t.c_cflag &= !(libc::CSIZE | libc::PARENB | libc::CSTOPB | libc::CRTSCTS);
        t.c_cflag |= libc::CS8 | libc::CLOCAL | libc::CREAD;
        if two_stop_bits {
            t.c_cflag |= libc::CSTOPB;
        }
        t.c_iflag &= !(libc::IXON | libc::IXOFF | libc::IXANY);
        t.c_cc[libc::VMIN] = 0;
        t.c_cc[libc::VTIME] = 0;
        check(|| unsafe { libc::cfsetispeed(&mut t, speed) })?;
        check(|| unsafe { libc::cfsetospeed(&mut t, speed) })?;
        check(|| unsafe { libc::tcsetattr(fd, libc::TCSANOW, &t) })?;
        Ok(())
    }

    /// Write all of `data`, waiting for room up to `STUCK` at a time.
    pub fn write_all(fd: &OwnedFd, mut data: &[u8]) -> io::Result<()> {
        let mut until = Instant::now() + STUCK;
        while !data.is_empty() {
            let n = unsafe { libc::write(fd.as_raw_fd(), data.as_ptr().cast(), data.len()) };
            if n > 0 {
                data = &data[n as usize..];
                until = Instant::now() + STUCK;
                continue;
            }
            if n == 0 {
                return Err(io::ErrorKind::WriteZero.into());
            }
            let e = io::Error::last_os_error();
            match e.kind() {
                io::ErrorKind::Interrupted => continue,
                io::ErrorKind::WouldBlock => {}
                _ => return Err(e),
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(stuck());
            }
            let mut p = libc::pollfd { fd: fd.as_raw_fd(), events: libc::POLLOUT, revents: 0 };
            check(|| unsafe { libc::poll(&mut p, 1, left.as_millis().max(1) as libc::c_int) })?;
        }
        Ok(())
    }

    /// Wait until what was written has gone out. `tcdrain` has no timeout,
    /// so first the output queue (`queued`, the OS's count of bytes not yet
    /// sent) is watched until it is empty, up to `STUCK`; `tcdrain` then
    /// waits only for the last byte. Where the count cannot be had,
    /// `tcdrain` alone.
    pub fn drain(fd: &OwnedFd, queued: impl Fn() -> io::Result<libc::c_int>) -> io::Result<()> {
        let until = Instant::now() + STUCK;
        while queued().is_ok_and(|n| n > 0) {
            if Instant::now() >= until {
                return Err(stuck());
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        check(|| unsafe { libc::tcdrain(fd.as_raw_fd()) }).map(drop)
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use std::io;
    use std::os::fd::{AsRawFd, OwnedFd};

    use super::{PortInfo, cu_label, unix};

    // From <sys/ttycom.h> and <IOKit/serial/ioss.h>, as ioctl takes them.
    const TIOCEXCL: libc::c_ulong = 0x2000_740d;
    const TIOCNXCL: libc::c_ulong = 0x2000_740e;
    const TIOCSBRK: libc::c_ulong = 0x2000_747b;
    const TIOCCBRK: libc::c_ulong = 0x2000_747a;
    /// `_IOR('t', 115, int)`: the bytes not yet sent.
    const TIOCOUTQ: libc::c_ulong = 0x4004_7473;
    /// `_IOW('T', 2, speed_t)`: any speed the driver can make.
    const IOSSIOSPEED: libc::c_ulong = 0x8000_0000
        | ((std::mem::size_of::<libc::speed_t>() as libc::c_ulong & 0x1fff) << 16)
        | ((b'T' as libc::c_ulong) << 8)
        | 2;

    /// Speeds tcsetattr takes; on macOS a speed_t is the rate itself.
    const STANDARD: [u32; 22] = [
        50, 75, 110, 134, 150, 200, 300, 600, 1200, 1800, 2400, 4800, 7200, 9600, 14400, 19200, 28800, 38400, 57600,
        76800, 115200, 230400,
    ];

    pub fn ports() -> Vec<PortInfo> {
        let Ok(dir) = std::fs::read_dir("/dev") else { return Vec::new() };
        dir.filter_map(|e| {
            let name = e.ok()?.file_name().into_string().ok()?;
            let label = cu_label(&name)?.to_string();
            Some(PortInfo { path: format!("/dev/{name}"), label })
        })
        .collect()
    }

    pub struct Port(OwnedFd);

    /// The port is let go of as it was taken (`TIOCEXCL`): the OS keeps a
    /// port exclusive for as long as anyone has it open, and opening it
    /// again (after a write it stopped taking) must not be refused.
    impl Drop for Port {
        fn drop(&mut self) {
            unsafe { libc::ioctl(self.0.as_raw_fd(), TIOCNXCL) };
        }
    }

    impl Port {
        pub fn open(path: &str, baud: u32, two_stop_bits: bool) -> io::Result<Self> {
            let fd = unix::open(path)?;
            let raw = fd.as_raw_fd();
            unix::check(|| unsafe { libc::ioctl(raw, TIOCEXCL) })?;
            if STANDARD.contains(&baud) {
                unix::configure(raw, baud as libc::speed_t, two_stop_bits)?;
            } else {
                // tcsetattr refuses other speeds: set everything else at a
                // standard one, then the real speed (and no tcsetattr after,
                // which would put the standard one back).
                unix::configure(raw, 9600, two_stop_bits)?;
                let speed = baud as libc::speed_t;
                unix::check(|| unsafe { libc::ioctl(raw, IOSSIOSPEED, &speed) })?;
            }
            Ok(Self(fd))
        }

        pub fn write_all(&mut self, data: &[u8]) -> io::Result<()> {
            unix::write_all(&self.0, data)
        }

        pub fn drain(&mut self) -> io::Result<()> {
            let raw = self.0.as_raw_fd();
            unix::drain(&self.0, || {
                let mut n: libc::c_int = 0;
                unix::check(|| unsafe { libc::ioctl(raw, TIOCOUTQ, &mut n) }).map(|_| n)
            })
        }

        pub fn set_break(&mut self, on: bool) -> io::Result<()> {
            let request = if on { TIOCSBRK } else { TIOCCBRK };
            unix::check(|| unsafe { libc::ioctl(self.0.as_raw_fd(), request) }).map(drop)
        }
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use std::io;
    use std::os::fd::{AsRawFd, OwnedFd};

    use super::{PortInfo, label_by_id, unix};

    /// Rates with a termios constant, which tcsetattr takes.
    const STANDARD: [(u32, libc::speed_t); 24] = [
        (50, libc::B50),
        (75, libc::B75),
        (110, libc::B110),
        (134, libc::B134),
        (150, libc::B150),
        (200, libc::B200),
        (300, libc::B300),
        (600, libc::B600),
        (1200, libc::B1200),
        (1800, libc::B1800),
        (2400, libc::B2400),
        (4800, libc::B4800),
        (9600, libc::B9600),
        (19200, libc::B19200),
        (38400, libc::B38400),
        (57600, libc::B57600),
        (115200, libc::B115200),
        (230400, libc::B230400),
        (460800, libc::B460800),
        (500000, libc::B500000),
        (576000, libc::B576000),
        (921600, libc::B921600),
        (1000000, libc::B1000000),
        (2000000, libc::B2000000),
    ];

    pub fn ports() -> Vec<PortInfo> {
        let Ok(dir) = std::fs::read_dir("/dev") else { return Vec::new() };
        let devices: Vec<String> = dir
            .filter_map(|e| e.ok()?.file_name().into_string().ok())
            .filter(|n| n.starts_with("ttyUSB") || n.starts_with("ttyACM"))
            .collect();
        let links: Vec<(String, String)> = std::fs::read_dir("/dev/serial/by-id")
            .map(|dir| {
                dir.filter_map(|e| {
                    let e = e.ok()?;
                    let target = std::fs::read_link(e.path()).ok()?.into_os_string().into_string().ok()?;
                    Some((e.file_name().into_string().ok()?, target))
                })
                .collect()
            })
            .unwrap_or_default();
        label_by_id(&devices, &links)
    }

    pub struct Port(OwnedFd);

    /// The port is let go of as it was taken (`TIOCEXCL`): the OS keeps a
    /// port exclusive for as long as anyone has it open, and opening it
    /// again (after a write it stopped taking) must not be refused.
    impl Drop for Port {
        fn drop(&mut self) {
            unsafe { libc::ioctl(self.0.as_raw_fd(), libc::TIOCNXCL) };
        }
    }

    impl Port {
        pub fn open(path: &str, baud: u32, two_stop_bits: bool) -> io::Result<Self> {
            let fd = unix::open(path)?;
            let raw = fd.as_raw_fd();
            unix::check(|| unsafe { libc::ioctl(raw, libc::TIOCEXCL) })?;
            match STANDARD.iter().find(|(rate, _)| *rate == baud) {
                Some(&(_, speed)) => unix::configure(raw, speed, two_stop_bits)?,
                None => {
                    // Everything else through termios, then the speed
                    // itself through termios2, which takes any rate.
                    unix::configure(raw, libc::B9600, two_stop_bits)?;
                    let mut t: libc::termios2 = unsafe { std::mem::zeroed() };
                    unix::check(|| unsafe { libc::ioctl(raw, libc::TCGETS2, &mut t) })?;
                    t.c_cflag &= !(libc::CBAUD | libc::CIBAUD);
                    t.c_cflag |= libc::BOTHER | (libc::BOTHER << libc::IBSHIFT);
                    t.c_ispeed = baud as libc::speed_t;
                    t.c_ospeed = baud as libc::speed_t;
                    unix::check(|| unsafe { libc::ioctl(raw, libc::TCSETS2, &t) })?;
                }
            }
            Ok(Self(fd))
        }

        pub fn write_all(&mut self, data: &[u8]) -> io::Result<()> {
            unix::write_all(&self.0, data)
        }

        pub fn drain(&mut self) -> io::Result<()> {
            let raw = self.0.as_raw_fd();
            unix::drain(&self.0, || {
                let mut n: libc::c_int = 0;
                unix::check(|| unsafe { libc::ioctl(raw, libc::TIOCOUTQ, &mut n) }).map(|_| n)
            })
        }

        pub fn set_break(&mut self, on: bool) -> io::Result<()> {
            let request = if on { libc::TIOCSBRK } else { libc::TIOCCBRK };
            unix::check(|| unsafe { libc::ioctl(self.0.as_raw_fd(), request) }).map(drop)
        }
    }
}

#[cfg(target_os = "windows")]
mod imp {
    use std::fs::File;
    use std::io::{self, Write};
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use std::ptr::{null, null_mut};

    use windows_sys::Win32::Devices::Communication::{
        COMMTIMEOUTS, ClearCommBreak, DCB, GetCommState, NOPARITY, ONESTOPBIT, SetCommBreak, SetCommState,
        SetCommTimeouts, TWOSTOPBITS,
    };
    use windows_sys::Win32::Foundation::{ERROR_MORE_DATA, ERROR_SUCCESS, HANDLE};
    use windows_sys::Win32::Storage::FileSystem::{FILE_SHARE_NONE, FlushFileBuffers};
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_LOCAL_MACHINE, KEY_READ, REG_SZ, RegCloseKey, RegEnumValueW, RegOpenKeyExW,
    };

    use super::PortInfo;

    fn check(ok: windows_sys::core::BOOL) -> io::Result<()> {
        if ok != 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
    }

    pub fn ports() -> Vec<PortInfo> {
        let mut key: HKEY = null_mut();
        let subkey: Vec<u16> = r"HARDWARE\DEVICEMAP\SERIALCOMM".encode_utf16().chain(Some(0)).collect();
        if unsafe { RegOpenKeyExW(HKEY_LOCAL_MACHINE, subkey.as_ptr(), 0, KEY_READ, &mut key) } != ERROR_SUCCESS {
            return Vec::new();
        }
        let mut ports = Vec::new();
        for index in 0.. {
            // A value name is at most 16383 characters.
            let mut name = vec![0u16; 16384];
            let mut name_len = name.len() as u32;
            let mut data = vec![0u16; 256];
            let mut data_len = (data.len() * 2) as u32;
            let mut kind = 0u32;
            let r = unsafe {
                RegEnumValueW(
                    key,
                    index,
                    name.as_mut_ptr(),
                    &mut name_len,
                    null(),
                    &mut kind,
                    data.as_mut_ptr().cast(),
                    &mut data_len,
                )
            };
            if r == ERROR_MORE_DATA {
                continue;
            }
            if r != ERROR_SUCCESS {
                break;
            }
            if kind != REG_SZ {
                continue;
            }
            let data = &data[..(data_len as usize / 2).min(data.len())];
            let end = data.iter().position(|&c| c == 0).unwrap_or(data.len());
            let port = String::from_utf16_lossy(&data[..end]).trim().to_string();
            if !port.is_empty() {
                ports.push(PortInfo { path: format!(r"\\.\{port}"), label: port });
            }
        }
        unsafe { RegCloseKey(key) };
        ports
    }

    /// The port, opened through std (CreateFileW, OPEN_EXISTING, here with
    /// no sharing), which also closes it.
    pub struct Port(File);

    impl Port {
        fn handle(&self) -> HANDLE {
            self.0.as_raw_handle()
        }

        pub fn open(path: &str, baud: u32, two_stop_bits: bool) -> io::Result<Self> {
            // "COM10" and up only open by their device path.
            let path = if path.starts_with(r"\\") { path.to_string() } else { format!(r"\\.\{path}") };
            let file = std::fs::OpenOptions::new().read(true).write(true).share_mode(FILE_SHARE_NONE).open(path)?;
            let port = Self(file);
            let handle = port.handle();

            let mut dcb: DCB = unsafe { std::mem::zeroed() };
            dcb.DCBlength = std::mem::size_of::<DCB>() as u32;
            check(unsafe { GetCommState(handle, &mut dcb) })?;
            dcb.BaudRate = baud;
            dcb.ByteSize = 8;
            dcb.Parity = NOPARITY;
            dcb.StopBits = if two_stop_bits { TWOSTOPBITS } else { ONESTOPBIT };
            // fBinary; DTR and RTS held on (fDtrControl, fRtsControl
            // ENABLE), as opening a port does on macOS and Linux; no parity
            // check, no CTS, DSR or XON/XOFF flow control, no abort on error.
            const F_BINARY: u32 = 1;
            const DTR_CONTROL_ENABLE: u32 = 1 << 4;
            const RTS_CONTROL_ENABLE: u32 = 1 << 12;
            dcb._bitfield = F_BINARY | DTR_CONTROL_ENABLE | RTS_CONTROL_ENABLE;
            check(unsafe { SetCommState(handle, &dcb) })?;

            // Reads return at once (nothing is read); a write gives up after
            // half a second plus a millisecond a byte, rather than hanging.
            let timeouts = COMMTIMEOUTS {
                ReadIntervalTimeout: u32::MAX,
                ReadTotalTimeoutMultiplier: 0,
                ReadTotalTimeoutConstant: 0,
                WriteTotalTimeoutMultiplier: 1,
                WriteTotalTimeoutConstant: 500,
            };
            check(unsafe { SetCommTimeouts(handle, &timeouts) })?;
            Ok(port)
        }

        pub fn write_all(&mut self, data: &[u8]) -> io::Result<()> {
            // A write that times out writes nothing, which write_all
            // reports as WriteZero.
            self.0.write_all(data).map_err(|e| match e.kind() {
                io::ErrorKind::WriteZero => io::Error::new(io::ErrorKind::TimedOut, "serial write timed out"),
                _ => e,
            })
        }

        pub fn drain(&mut self) -> io::Result<()> {
            check(unsafe { FlushFileBuffers(self.handle()) })
        }

        pub fn set_break(&mut self, on: bool) -> io::Result<()> {
            let handle = self.handle();
            check(unsafe { if on { SetCommBreak(handle) } else { ClearCommBreak(handle) } })
        }
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
mod imp {
    use std::io;

    use super::PortInfo;

    pub fn ports() -> Vec<PortInfo> {
        Vec::new()
    }

    pub enum Port {}

    impl Port {
        pub fn open(_: &str, _: u32, _: bool) -> io::Result<Self> {
            Err(io::ErrorKind::Unsupported.into())
        }

        pub fn write_all(&mut self, _: &[u8]) -> io::Result<()> {
            match *self {}
        }

        pub fn drain(&mut self) -> io::Result<()> {
            match *self {}
        }

        pub fn set_break(&mut self, _: bool) -> io::Result<()> {
            match *self {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_send<T: Send>() {}

    #[test]
    fn serial_is_send() {
        assert_send::<Serial>();
    }

    #[test]
    fn ports_does_not_panic() {
        let ports = ports();
        assert!(ports.windows(2).all(|w| w[0].label <= w[1].label));
    }

    #[test]
    fn cu_labels() {
        assert_eq!(cu_label("cu.usbserial-EN123456"), Some("usbserial-EN123456"));
        assert_eq!(cu_label("cu.usbmodem1101"), Some("usbmodem1101"));
        assert_eq!(cu_label("cu.Bluetooth-Incoming-Port"), None);
        assert_eq!(cu_label("cu.debug-console"), None);
        assert_eq!(cu_label("tty.usbserial-EN123456"), None);
        assert_eq!(cu_label("cu."), None);
    }

    #[test]
    fn labels_by_id() {
        let devices = ["ttyUSB0", "ttyUSB1", "ttyACM0"].map(String::from);
        let links = [
            ("usb-ENTTEC_DMX_USB_PRO_EN123456-if00-port0", "../../ttyUSB1"),
            ("usb-Arduino_Uno_1234-if00", "../../ttyACM0"),
            ("usb-Other_ttyUSB0x-if00", "../../ttyUSB10"),
        ]
        .map(|(l, t)| (l.to_string(), t.to_string()));
        let ports = label_by_id(&devices, &links);
        let labels: Vec<_> = ports.iter().map(|p| (p.path.as_str(), p.label.as_str())).collect();
        assert_eq!(
            labels,
            [
                ("/dev/ttyUSB0", "ttyUSB0"),
                ("/dev/ttyUSB1", "usb-ENTTEC_DMX_USB_PRO_EN123456-if00-port0"),
                ("/dev/ttyACM0", "usb-Arduino_Uno_1234-if00"),
            ]
        );
    }

    #[test]
    fn labels_by_id_takes_the_first_of_several_links() {
        let devices = ["ttyUSB0".to_string()];
        let links = [("usb-B", "../../ttyUSB0"), ("usb-A", "/dev/ttyUSB0")].map(|(l, t)| (l.to_string(), t.to_string()));
        assert_eq!(label_by_id(&devices, &links)[0].label, "usb-A");
    }

    #[test]
    fn zero_baud_is_refused() {
        let e = Serial::open("/nonexistent", 0, false).err().unwrap();
        assert_eq!(e.kind(), std::io::ErrorKind::InvalidInput);
    }

    #[cfg(unix)]
    mod pty {
        use std::ffi::CStr;
        use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
        use std::time::{Duration, Instant};

        use super::super::Serial;

        /// A pseudo-terminal: the master end, and the slave's path (its fd
        /// kept open too, so the pair lasts).
        fn pty() -> (OwnedFd, OwnedFd, String) {
            let (mut master, mut slave) = (-1, -1);
            let mut name = [0 as libc::c_char; 128];
            let r = unsafe { libc::openpty(&mut master, &mut slave, name.as_mut_ptr(), std::ptr::null_mut(), std::ptr::null_mut()) };
            assert_eq!(r, 0, "openpty: {}", std::io::Error::last_os_error());
            let path = unsafe { CStr::from_ptr(name.as_ptr()) }.to_str().unwrap().to_string();
            unsafe { (OwnedFd::from_raw_fd(master), OwnedFd::from_raw_fd(slave), path) }
        }

        /// Read `n` bytes from `fd`, giving up after five seconds.
        fn read_exact(fd: &OwnedFd, n: usize) -> Vec<u8> {
            let deadline = Instant::now() + Duration::from_secs(5);
            let mut got = Vec::new();
            while got.len() < n {
                let left = deadline.saturating_duration_since(Instant::now());
                assert!(!left.is_zero(), "timed out with {got:?}");
                let mut p = libc::pollfd { fd: fd.as_raw_fd(), events: libc::POLLIN, revents: 0 };
                let r = unsafe { libc::poll(&mut p, 1, left.as_millis() as libc::c_int) };
                if r <= 0 {
                    continue;
                }
                let mut buf = [0u8; 256];
                let k = unsafe { libc::read(fd.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len()) };
                assert!(k >= 0, "read: {}", std::io::Error::last_os_error());
                got.extend_from_slice(&buf[..k as usize]);
            }
            got
        }

        #[test]
        fn bytes_arrive_unchanged() {
            let (master, _slave, path) = pty();
            let mut serial = Serial::open(&path, 115200, false).unwrap();
            let data: Vec<u8> = [0x00, 0x7E, 0xE7, 0x0A, 0x0D, 0x03, 0x11, 0x13, 0x7F, 0xFF, 0x0D, 0x0A]
                .into_iter()
                .chain(0..=255)
                .collect();
            serial.write_all(&data).unwrap();
            assert_eq!(read_exact(&master, data.len()), data);
            // Everything has been read, so draining has nothing to wait for.
            serial.drain().unwrap();
        }

        #[test]
        fn two_stop_bits_open() {
            let (master, _slave, path) = pty();
            let mut serial = Serial::open(&path, 57600, true).unwrap();
            serial.write_all(b"\r\n").unwrap();
            assert_eq!(read_exact(&master, 2), b"\r\n");
        }

        #[test]
        fn break_on_and_off() {
            let (_master, _slave, path) = pty();
            let mut serial = Serial::open(&path, 115200, false).unwrap();
            serial.set_break(true).unwrap();
            serial.set_break(false).unwrap();
        }

        /// macOS ptys refuse IOSSIOSPEED, so only Linux's custom speed path
        /// runs here.
        #[cfg(target_os = "linux")]
        #[test]
        fn dmx_speed_through_termios2() {
            let (master, slave, path) = pty();
            let mut serial = Serial::open(&path, 250000, true).unwrap();
            let mut t: libc::termios2 = unsafe { std::mem::zeroed() };
            assert_eq!(unsafe { libc::ioctl(slave.as_raw_fd(), libc::TCGETS2, &mut t) }, 0);
            assert_eq!((t.c_ispeed, t.c_ospeed), (250000, 250000));
            assert_eq!(t.c_cflag & libc::CBAUD, libc::BOTHER);
            assert_eq!(t.c_cflag & libc::CSIZE, libc::CS8);
            assert_ne!(t.c_cflag & libc::CSTOPB, 0);
            assert_eq!(t.c_cflag & (libc::PARENB | libc::CRTSCTS), 0);
            assert_eq!(t.c_lflag & (libc::ECHO | libc::ICANON), 0);
            serial.write_all(&[0x00, 0x0A, 0xFF]).unwrap();
            assert_eq!(read_exact(&master, 3), [0x00, 0x0A, 0xFF]);
        }

        // macOS ptys don't honour TIOCEXCL; Linux ptys do.
        #[cfg(target_os = "linux")]
        #[test]
        fn port_is_exclusive() {
            let (_master, _slave, path) = pty();
            let _serial = Serial::open(&path, 115200, false).unwrap();
            // Root may open an exclusive tty regardless.
            if unsafe { libc::geteuid() } != 0 {
                assert!(Serial::open(&path, 115200, false).is_err());
            }
        }
    }
}
