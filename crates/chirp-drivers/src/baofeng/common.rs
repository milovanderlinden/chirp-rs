//! Clone protocol shared by Baofeng HT-style radios.
//! Ported from CHIRP `chirp/drivers/baofeng_common.py` (Jim Unroe KC9HI et al.).

use std::time::Duration;

use chirp_core::radio::{Progress, ProgressFn};
use chirp_core::{Error, Result, Transport};

const STIMEOUT: Duration = Duration::from_millis(1500);
const BLOCK_DELAY: Duration = Duration::from_millis(50);
const ACK: u8 = 0x06;

/// Per-model clone parameters (the `_magic`, `_mem_size`, ... class attributes in CHIRP).
#[derive(Debug, Clone, Copy)]
pub struct CloneParams {
    pub magics: &'static [&'static [u8]],
    pub magic_response_length: usize,
    pub fw_ver_start: usize,
    pub recv_block_size: usize,
    pub mem_size: usize,
    pub ack_block: bool,
    /// Address ranges written on upload when the aux area must be skipped.
    pub ranges: &'static [(usize, usize)],
    pub send_block_size: usize,
    pub vendor: &'static str,
}

fn rawrecv(t: &mut dyn Transport, n: usize) -> Result<Vec<u8>> {
    let d = t.read(n)?;
    if d.is_empty() {
        return Err(Error::NoResponse);
    }
    if d.len() != n {
        return Err(Error::Radio(format!(
            "error reading data from radio: wanted {n} bytes, got {}",
            d.len()
        )));
    }
    Ok(d)
}

fn make_frame(cmd: u8, addr: usize, len: usize, data: &[u8]) -> Vec<u8> {
    let mut f = vec![cmd, (addr >> 8) as u8, addr as u8, len as u8];
    f.extend_from_slice(data);
    f
}

fn check_header(hdr: &[u8], addr: usize, len: usize) -> Result<()> {
    let (c, a, l) = (
        hdr[0],
        u16::from_be_bytes([hdr[1], hdr[2]]) as usize,
        hdr[3] as usize,
    );
    if c != b'X' || a != addr || l != len {
        return Err(Error::Radio(format!(
            "unknown response for block 0x{addr:04x} (cmd {c:02x} addr {a:04x} len {l:02x})"
        )));
    }
    Ok(())
}

/// Reads one block with its own ACK handshake (used for the aux/firmware area).
fn read_block(
    t: &mut dyn Transport,
    p: &CloneParams,
    start: usize,
    size: usize,
    first: bool,
) -> Result<Vec<u8>> {
    t.write_all(&make_frame(b'S', start, size, &[]))?;
    if p.ack_block && !first {
        let ack = t.read(1)?;
        if ack != [ACK] {
            return Err(Error::Radio(format!(
                "radio refused to send block 0x{start:04x}"
            )));
        }
    }
    let hdr = t.read(4)?;
    if hdr.len() != 4 {
        return Err(Error::Radio(format!(
            "radio refused to send block 0x{start:04x}"
        )));
    }
    check_header(&hdr, start, size)?;
    let chunk = t.read(size)?;
    if chunk.is_empty() {
        return Err(Error::Radio(format!(
            "radio did not send block 0x{start:04x}"
        )));
    }
    if chunk.len() != size {
        return Err(Error::Radio(format!(
            "radio sent incomplete block 0x{start:04x}"
        )));
    }
    t.write_all(&[ACK])?;
    t.sleep(BLOCK_DELAY);
    Ok(chunk)
}

/// Returns (firmware version, has_dropped_byte).
///
/// Newer radios return bad data for the aux area unless another block is read
/// first, hence the throwaway read of 0x1E80. Some radios also drop the byte
/// at 0x1FCF when read in 0x40-byte blocks; that is detected here.
fn radio_firmware_version(t: &mut dyn Transport, p: &CloneParams) -> Result<(Vec<u8>, bool)> {
    read_block(t, p, 0x1E80, 0x40, true)?;
    let block1 = read_block(t, p, 0x1EC0, 0x40, false)?;
    let block2 = read_block(t, p, 0x1FC0, 0x40, false)?;
    Ok((block1[48..62].to_vec(), block2[15] == 0xFF))
}

struct AuxData {
    area1: Vec<u8>,
    area2: Vec<u8>,
    area3: Vec<u8>,
    dropped_byte: bool,
}

fn aux_data_from_radio(t: &mut dyn Transport, p: &CloneParams) -> Result<AuxData> {
    read_block(t, p, 0x1E80, 0x40, true)?;
    read_block(t, p, 0x1EC0, 0x40, false)?;
    let b2 = read_block(t, p, 0x1F00, 0x40, false)?;
    let b3 = read_block(t, p, 0x1F40, 0x40, false)?;
    let b4 = read_block(t, p, 0x1F80, 0x40, false)?;
    let b5 = read_block(t, p, 0x1FC0, 0x40, false)?;
    let mut area1 = b2;
    area1.extend_from_slice(&b3[0..32]);
    Ok(AuxData {
        area1,
        area2: b3[48..64].to_vec(),
        area3: b4[16..64].to_vec(),
        dropped_byte: b5[15] == 0xFF,
    })
}

/// Puts the radio in programming mode and returns its identification reply.
fn do_ident(t: &mut dyn Transport, p: &CloneParams, magic: &[u8]) -> Result<Vec<u8>> {
    t.configure(9600, STIMEOUT)?;
    t.clear_input()?;
    t.write_all(magic)?;
    let ack = rawrecv(t, 1)?;
    if ack != [ACK] {
        return Err(Error::Radio("unexpected response from radio".into()));
    }
    t.write_all(&[0x02])?;
    let ident = rawrecv(t, p.magic_response_length)?;
    if ident.first() != Some(&0xAA) || ident.last() != Some(&0xDD) {
        return Err(Error::Radio(format!(
            "unexpected ident response: {ident:02x?}"
        )));
    }
    t.write_all(&[ACK])?;
    let ack = rawrecv(t, 1)?;
    if ack != [ACK] {
        return Err(Error::Radio("radio refused clone".into()));
    }
    Ok(ident)
}

fn ident_radio(t: &mut dyn Transport, p: &CloneParams) -> Result<Vec<u8>> {
    let mut last = Error::NoResponse;
    for (i, magic) in p.magics.iter().enumerate() {
        match do_ident(t, p, magic) {
            Ok(id) => return Ok(id),
            Err(e) => {
                last = e;
                if i + 1 < p.magics.len() {
                    t.sleep(Duration::from_secs(2));
                }
            }
        }
    }
    Err(last)
}

/// Downloads the full memory map. The ident reply is appended, as CHIRP does,
/// giving an image of `mem_size + magic_response_length` bytes.
pub fn download(t: &mut dyn Transport, p: &CloneParams, progress: ProgressFn) -> Result<Vec<u8>> {
    let ident = ident_radio(t, p)?;
    let (_fw, dropped_byte) = radio_firmware_version(t, p)?;

    let mut status = Progress {
        cur: 0,
        max: p.mem_size / p.recv_block_size,
        msg: "Cloning from radio...".into(),
    };
    progress(&status);

    let mut passes = vec![(0, p.mem_size, p.recv_block_size)];
    if dropped_byte {
        // Read the last block in 0x10 chunks so the dropped byte isn't lost.
        let tail = p.mem_size - p.recv_block_size;
        passes = vec![(0, tail, p.recv_block_size), (tail, p.mem_size, 0x10)];
    }

    let mut data = Vec::with_capacity(p.mem_size + ident.len());
    for (start, end, bs) in passes {
        for addr in (start..end).step_by(bs) {
            t.write_all(&make_frame(b'S', addr, bs, &[]))?;
            if p.ack_block {
                let ack = rawrecv(t, 1)?;
                if ack != [ACK] {
                    return Err(Error::Radio(format!(
                        "radio refused to send block 0x{addr:04x}"
                    )));
                }
            }
            let hdr = rawrecv(t, 4)?;
            let d = rawrecv(t, bs)?;
            check_header(&hdr, addr, bs)?;
            t.write_all(&[ACK])?;
            t.sleep(BLOCK_DELAY);
            data.extend_from_slice(&d);
            status.cur = addr / bs;
            progress(&status);
        }
    }
    data.extend_from_slice(&ident);
    Ok(data)
}

/// Uploads `image`. The calibration/aux area is only written when it matches
/// what is already in the radio, so an image from another radio cannot
/// overwrite this radio's calibration.
pub fn upload(
    t: &mut dyn Transport,
    p: &CloneParams,
    image: &[u8],
    progress: ProgressFn,
) -> Result<()> {
    if image.len() < p.mem_size {
        return Err(Error::InvalidData(
            "image is smaller than the radio's memory".into(),
        ));
    }
    ident_radio(t, p)?;
    let aux = aux_data_from_radio(t, p)?;

    let aux_matched = image[0x1F00..0x1F60] == aux.area1[..]
        && image[0x1F70..0x1F80] == aux.area2[..]
        && image[0x1F90..0x1FC0] == aux.area3[..];

    if aux.dropped_byte && !aux_matched {
        return Err(Error::Radio(
            "image not supported by this radio. You must 1) download from the radio, \
             2) make changes, 3) upload back to the same radio"
                .into(),
        ));
    }

    const FULL: &[(usize, usize)] = &[(0x0000, 0x0DF0), (0x0E00, 0x1800), (0x1E80, 0x2000)];
    let ranges = if aux.dropped_byte || (aux_matched && p.vendor != "BTECH") {
        FULL
    } else {
        p.ranges
    };

    let mut status = Progress {
        cur: 0,
        max: p.mem_size / p.send_block_size,
        msg: "Cloning to radio...".into(),
    };
    progress(&status);

    for &(start, end) in ranges {
        for addr in (start..end).step_by(p.send_block_size) {
            let chunk = &image[addr..addr + p.send_block_size];
            t.write_all(&make_frame(b'X', addr, p.send_block_size, chunk))?;
            t.sleep(BLOCK_DELAY);
            let ack = rawrecv(t, 1)?;
            if ack != [ACK] {
                return Err(Error::Radio(format!("bad ack writing block 0x{addr:04x}")));
            }
            status.cur = addr / p.send_block_size;
            progress(&status);
        }
    }
    Ok(())
}
