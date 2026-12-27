//! Little-endian reads that fail instead of panicking.
use anyhow::{Context, Result};

pub fn at(d: &[u8], o: usize, n: usize) -> Result<&[u8]> {
    o.checked_add(n)
        .and_then(|end| d.get(o..end))
        .with_context(|| format!("offset {o:#x}+{n:#x} is outside the file ({:#x} bytes)", d.len()))
}
/// `N` bytes at `o`.
pub fn array<const N: usize>(d: &[u8], o: usize) -> Result<[u8; N]> {
    Ok(at(d, o, N)?.try_into()?)
}
pub fn u16(d: &[u8], o: usize) -> Result<u16> {
    array(d, o).map(u16::from_le_bytes)
}
pub fn i16(d: &[u8], o: usize) -> Result<i16> {
    array(d, o).map(i16::from_le_bytes)
}
pub fn u32(d: &[u8], o: usize) -> Result<u32> {
    array(d, o).map(u32::from_le_bytes)
}
/// A u32 used as an offset or a count.
pub fn word(d: &[u8], o: usize) -> Result<usize> {
    Ok(u32(d, o)? as usize)
}
