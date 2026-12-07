//! Byte transport to a radio. Drivers only see this trait, so the clone
//! protocols can be tested against an in-memory emulator.

use std::time::Duration;

use crate::Result;

pub trait Transport: Send {
    /// Sets line speed and read timeout (8N1 is assumed).
    fn configure(&mut self, baud: u32, timeout: Duration) -> Result<()>;
    fn write_all(&mut self, data: &[u8]) -> Result<()>;
    /// Reads up to `n` bytes, returning fewer if the timeout expires (like pyserial `read`).
    fn read(&mut self, n: usize) -> Result<Vec<u8>>;
    /// Discards any pending input.
    fn clear_input(&mut self) -> Result<()>;
    /// Inter-block delay. Emulators override this to run tests quickly.
    fn sleep(&mut self, d: Duration) {
        std::thread::sleep(d);
    }
}

#[cfg(feature = "serial")]
pub use serial::{list_ports, SerialTransport};

#[cfg(feature = "serial")]
mod serial {
    use super::*;
    use crate::Error;
    use std::io::{Read, Write};
    use std::time::Instant;

    pub struct SerialTransport {
        port: Box<dyn serialport::SerialPort>,
        timeout: Duration,
    }

    fn io(e: serialport::Error) -> Error {
        Error::Io(std::io::Error::other(e))
    }

    impl SerialTransport {
        pub fn open(path: &str) -> Result<Self> {
            let timeout = Duration::from_millis(1500);
            let port = serialport::new(path, 9600)
                .timeout(timeout)
                .open()
                .map_err(io)?;
            Ok(SerialTransport { port, timeout })
        }
    }

    impl Transport for SerialTransport {
        fn configure(&mut self, baud: u32, timeout: Duration) -> Result<()> {
            self.port.set_baud_rate(baud).map_err(io)?;
            self.port.set_parity(serialport::Parity::None).map_err(io)?;
            self.port
                .set_data_bits(serialport::DataBits::Eight)
                .map_err(io)?;
            self.port
                .set_stop_bits(serialport::StopBits::One)
                .map_err(io)?;
            self.port.set_timeout(timeout).map_err(io)?;
            self.timeout = timeout;
            Ok(())
        }

        fn write_all(&mut self, data: &[u8]) -> Result<()> {
            self.port.write_all(data)?;
            self.port.flush()?;
            Ok(())
        }

        fn read(&mut self, n: usize) -> Result<Vec<u8>> {
            let mut buf = vec![0u8; n];
            let mut got = 0;
            let deadline = Instant::now() + self.timeout;
            while got < n && Instant::now() < deadline {
                match self.port.read(&mut buf[got..]) {
                    Ok(0) => break,
                    Ok(k) => got += k,
                    Err(e) if e.kind() == std::io::ErrorKind::TimedOut => break,
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(e) => return Err(e.into()),
                }
            }
            buf.truncate(got);
            Ok(buf)
        }

        fn clear_input(&mut self) -> Result<()> {
            self.port.clear(serialport::ClearBuffer::Input).map_err(io)
        }
    }

    /// Serial ports found on this machine (e.g. /dev/ttyUSB0).
    pub fn list_ports() -> Vec<String> {
        serialport::available_ports()
            .map(|v| v.into_iter().map(|p| p.port_name).collect())
            .unwrap_or_default()
    }
}
