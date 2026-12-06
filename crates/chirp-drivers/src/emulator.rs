//! An in-memory emulation of a Baofeng clone-mode radio, for testing the
//! protocol without hardware.

use std::collections::VecDeque;
use std::time::Duration;

use chirp_core::{Result, Transport};

pub struct BaofengEmulator {
    pub memory: Vec<u8>,
    magic: Vec<u8>,
    ident: Vec<u8>,
    rx: Vec<u8>,
    tx: VecDeque<u8>,
    in_program_mode: bool,
    awaiting_ident_ack: bool,
    /// The radio does not ACK the first read request after identification.
    first_read: bool,
    /// Blocks written by an upload, as (address, length).
    pub writes: Vec<(usize, usize)>,
}

impl BaofengEmulator {
    pub fn new(memory: Vec<u8>, magic: &[u8], ident: &[u8]) -> Self {
        BaofengEmulator {
            memory,
            magic: magic.to_vec(),
            ident: ident.to_vec(),
            rx: Vec::new(),
            tx: VecDeque::new(),
            in_program_mode: false,
            awaiting_ident_ack: false,
            first_read: true,
            writes: Vec::new(),
        }
    }

    fn process(&mut self) {
        loop {
            if !self.in_program_mode {
                if self.rx.starts_with(&self.magic) {
                    self.rx.drain(..self.magic.len());
                    self.tx.push_back(0x06);
                    self.in_program_mode = true;
                    continue;
                }
                return;
            }
            match self.rx.first().copied() {
                Some(0x02) => {
                    self.rx.remove(0);
                    self.tx.extend(self.ident.iter());
                    self.awaiting_ident_ack = true;
                }
                Some(0x06) if self.awaiting_ident_ack => {
                    self.rx.remove(0);
                    self.awaiting_ident_ack = false;
                    self.first_read = true;
                    self.tx.push_back(0x06);
                }
                Some(0x06) => {
                    self.rx.remove(0);
                }
                Some(b'S') if self.rx.len() >= 4 => {
                    let addr = u16::from_be_bytes([self.rx[1], self.rx[2]]) as usize;
                    let len = self.rx[3] as usize;
                    self.rx.drain(..4);
                    if !self.first_read {
                        self.tx.push_back(0x06);
                    }
                    self.first_read = false;
                    self.tx
                        .extend([b'X', self.rx_hi(addr), addr as u8, len as u8]);
                    self.tx.extend(self.memory[addr..addr + len].iter());
                }
                Some(b'X') if self.rx.len() >= 4 => {
                    let addr = u16::from_be_bytes([self.rx[1], self.rx[2]]) as usize;
                    let len = self.rx[3] as usize;
                    if self.rx.len() < 4 + len {
                        return;
                    }
                    let data: Vec<u8> = self.rx.drain(..4 + len).skip(4).collect();
                    self.memory[addr..addr + len].copy_from_slice(&data);
                    self.writes.push((addr, len));
                    self.tx.push_back(0x06);
                }
                _ => return,
            }
        }
    }

    fn rx_hi(&self, addr: usize) -> u8 {
        (addr >> 8) as u8
    }
}

impl Transport for BaofengEmulator {
    fn configure(&mut self, _baud: u32, _timeout: Duration) -> Result<()> {
        Ok(())
    }
    fn write_all(&mut self, data: &[u8]) -> Result<()> {
        self.rx.extend_from_slice(data);
        self.process();
        Ok(())
    }
    fn read(&mut self, n: usize) -> Result<Vec<u8>> {
        let k = n.min(self.tx.len());
        Ok(self.tx.drain(..k).collect())
    }
    fn clear_input(&mut self) -> Result<()> {
        self.tx.clear();
        Ok(())
    }
    fn sleep(&mut self, _d: Duration) {}
}
