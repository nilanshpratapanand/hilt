//! Reading and writing another process's memory, for games with no mod framework.
//!
//! Everything here works on the [`Mem`] trait, so pattern scans, pointer chains and patches are
//! tested against [`FakeMem`] on any OS. The real process lives in `process.rs` (Windows).

use std::collections::BTreeMap;

/// A process (or a fake one) whose memory can be read and written.
pub trait Mem {
    /// Fill `buf` from `addr`. False if any byte can't be read.
    fn read(&self, addr: u64, buf: &mut [u8]) -> bool;
    /// Write `bytes` at `addr`, making the page writable for the write if needed.
    fn write(&self, addr: u64, bytes: &[u8]) -> bool;
    /// `(base, size)` of a loaded module, the main exe when `name` is `None`.
    fn module(&self, name: Option<&str>) -> Option<(u64, u64)>;
    /// False once the process has exited.
    fn alive(&self) -> bool {
        true
    }

    /// Copy of `[base, base + size)`, unreadable pages left as zeros.
    fn read_image(&self, base: u64, size: u64) -> Vec<u8> {
        const CHUNK: u64 = 1 << 20;
        const PAGE: u64 = 0x1000;
        let mut out = vec![0u8; size as usize];
        let mut off = 0u64;
        while off < size {
            let n = CHUNK.min(size - off);
            let dst = &mut out[off as usize..(off + n) as usize];
            if !self.read(base + off, dst) {
                // Some pages in this chunk aren't readable: go page by page.
                let mut p = 0u64;
                while p < n {
                    let m = PAGE.min(n - p);
                    let d = &mut dst[p as usize..(p + m) as usize];
                    if !self.read(base + off + p, d) {
                        d.fill(0);
                    }
                    p += m;
                }
            }
            off += n;
        }
        out
    }
}

/// Shared access (tests keep a handle to the fake game the runner owns).
impl<T: Mem + ?Sized> Mem for std::rc::Rc<T> {
    fn read(&self, addr: u64, buf: &mut [u8]) -> bool {
        (**self).read(addr, buf)
    }
    fn write(&self, addr: u64, bytes: &[u8]) -> bool {
        (**self).write(addr, bytes)
    }
    fn module(&self, name: Option<&str>) -> Option<(u64, u64)> {
        (**self).module(name)
    }
    fn alive(&self) -> bool {
        (**self).alive()
    }
}

/// A byte pattern like `48 8B 05 ?? ?? ?? ??`, `??` (or `?`) matching any byte.
#[derive(Debug, Clone, PartialEq)]
pub struct Pattern(Vec<Option<u8>>);

impl Pattern {
    pub fn parse(s: &str) -> Result<Pattern, String> {
        let mut v = Vec::new();
        for t in s.split_whitespace() {
            if t == "??" || t == "?" {
                v.push(None);
            } else if t.len() == 2 {
                v.push(Some(u8::from_str_radix(t, 16).map_err(|_| format!("bad byte \"{t}\" in pattern"))?));
            } else {
                return Err(format!("bad byte \"{t}\" in pattern"));
            }
        }
        if v.iter().all(Option::is_none) {
            return Err("pattern needs at least one fixed byte".into());
        }
        Ok(Pattern(v))
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Offsets of every match in `hay`, at most `limit`.
    pub fn find_all(&self, hay: &[u8], limit: usize) -> Vec<usize> {
        let mut out = Vec::new();
        let n = self.0.len();
        if n == 0 || hay.len() < n {
            return out;
        }
        // Anchor on the first fixed byte so most positions are skipped fast.
        let (anchor, first) = self.0.iter().enumerate().find_map(|(i, b)| b.map(|b| (i, b))).expect("checked in parse");
        let mut i = anchor;
        while i + (n - anchor) <= hay.len() {
            match hay[i..hay.len() - (n - anchor) + 1].iter().position(|&b| b == first) {
                None => break,
                Some(p) => i += p,
            }
            let start = i - anchor;
            if self.0.iter().zip(&hay[start..start + n]).all(|(want, got)| want.is_none_or(|w| w == *got)) {
                out.push(start);
                if out.len() >= limit {
                    break;
                }
            }
            i += 1;
        }
        out
    }
}

/// Parse `"90 90 EB"` into bytes (no wildcards).
pub fn parse_bytes(s: &str) -> Result<Vec<u8>, String> {
    s.split_whitespace().map(|t| u8::from_str_radix(t, 16).map_err(|_| format!("bad byte \"{t}\""))).collect()
}

pub fn read_u64(m: &dyn Mem, addr: u64) -> Option<u64> {
    let mut b = [0u8; 8];
    m.read(addr, &mut b).then(|| u64::from_le_bytes(b))
}

pub fn read_i32(m: &dyn Mem, addr: u64) -> Option<i32> {
    let mut b = [0u8; 4];
    m.read(addr, &mut b).then(|| i32::from_le_bytes(b))
}

/// A pointer that can be followed: not null and in the user-mode range.
fn usable(p: u64) -> bool {
    (0x10000..0x7FFF_FFFF_FFFF).contains(&p)
}

/// Cheat Engine–style chain: read the pointer at `base`, then for every offset but the last add
/// it and read again; the last offset is added without reading. `chain(b, [])` is `[b]`.
pub fn chain(m: &dyn Mem, base: u64, offsets: &[i64]) -> Option<u64> {
    let mut p = read_u64(m, base).filter(|&p| usable(p))?;
    for (i, off) in offsets.iter().enumerate() {
        let a = p.checked_add_signed(*off)?;
        if i + 1 == offsets.len() {
            return Some(a);
        }
        p = read_u64(m, a).filter(|&p| usable(p))?;
    }
    Some(p)
}

/// Target of a RIP-relative instruction at `addr`: its 32-bit displacement sits at
/// `addr + disp_at`, and it is counted from the end of the instruction (`addr + len`).
pub fn rip(m: &dyn Mem, addr: u64, disp_at: u64, len: u64) -> Option<u64> {
    let d = read_i32(m, addr + disp_at)?;
    (addr + len).checked_add_signed(d as i64)
}

/// Byte patches and switched bits that must be put back when cheats stop or Hilt detaches.
#[derive(Default, Debug)]
pub struct Restore {
    /// id -> (address, original bytes)
    saved: BTreeMap<String, (u64, Vec<u8>)>,
}

impl Restore {
    /// Write `bytes` at `addr` under `id`, saving what was there the first time. If `expect` is
    /// given, the current bytes must match it (or already be our patch), so a different game
    /// build is never patched blindly.
    pub fn patch(&mut self, m: &dyn Mem, id: &str, addr: u64, bytes: &[u8], expect: Option<&[u8]>) -> Result<(), String> {
        if let Some((a, _)) = self.saved.get(id) {
            if *a != addr {
                return Err(format!("{id}: already patched at another address"));
            }
            return if m.write(addr, bytes) { Ok(()) } else { Err(format!("{id}: write failed")) };
        }
        let mut cur = vec![0u8; bytes.len()];
        if !m.read(addr, &mut cur) {
            return Err(format!("{id}: can't read {addr:#x}"));
        }
        if let Some(e) = expect
            && e != cur.as_slice()
            && cur != bytes
        {
            return Err(format!("{id}: game code differs from what Hilt expects (other game version?)"));
        }
        if !m.write(addr, bytes) {
            return Err(format!("{id}: write failed"));
        }
        self.saved.insert(id.to_string(), (addr, cur));
        Ok(())
    }

    /// Put one patch back. True if something was restored.
    pub fn unpatch(&mut self, m: &dyn Mem, id: &str) -> bool {
        match self.saved.remove(id) {
            Some((a, orig)) => m.write(a, &orig),
            None => false,
        }
    }

    /// Set or clear `mask` in the byte at `addr`. Turning it on saves the original byte; turning
    /// it off writes the saved bit back (not just a 0), so the game's own setting survives.
    pub fn flag(&mut self, m: &dyn Mem, id: &str, addr: u64, mask: u8, on: bool) -> Result<(), String> {
        let mut b = [0u8; 1];
        if !m.read(addr, &mut b) {
            return Err(format!("{id}: can't read {addr:#x}"));
        }
        if on {
            self.saved.entry(id.to_string()).or_insert((addr, vec![b[0]]));
            if b[0] & mask != mask && !m.write(addr, &[b[0] | mask]) {
                return Err(format!("{id}: write failed"));
            }
        } else if let Some((a, orig)) = self.saved.remove(id) {
            // Restore at the address the original came from, which may differ from `addr`.
            if a != addr && !m.read(a, &mut b) {
                return Err(format!("{id}: can't read {a:#x}"));
            }
            let v = (b[0] & !mask) | (orig[0] & mask);
            if v != b[0] && !m.write(a, &[v]) {
                return Err(format!("{id}: write failed"));
            }
        }
        Ok(())
    }

    pub fn is_saved(&self, id: &str) -> bool {
        self.saved.contains_key(id)
    }

    /// Put everything back (cheats off, Hilt closing, game detaching).
    pub fn restore_all(&mut self, m: &dyn Mem) {
        for (_, (a, orig)) in std::mem::take(&mut self.saved) {
            let _ = m.write(a, &orig);
        }
    }
}

/// An in-memory stand-in for a game process, for tests.
#[derive(Default)]
pub struct FakeMem {
    pub regions: std::cell::RefCell<Vec<(u64, Vec<u8>)>>,
    pub modules: Vec<(String, u64, u64)>,
}

impl FakeMem {
    pub fn with(regions: Vec<(u64, Vec<u8>)>) -> Self {
        FakeMem { regions: std::cell::RefCell::new(regions), modules: Vec::new() }
    }

    pub fn module(mut self, name: &str, base: u64, size: u64) -> Self {
        self.modules.push((name.to_string(), base, size));
        self
    }

    fn locate(&self, addr: u64, len: usize) -> Option<(usize, usize)> {
        self.regions.borrow().iter().enumerate().find_map(|(i, (b, data))| {
            (addr >= *b && addr + len as u64 <= b + data.len() as u64).then(|| (i, (addr - b) as usize))
        })
    }
}

impl Mem for FakeMem {
    fn read(&self, addr: u64, buf: &mut [u8]) -> bool {
        match self.locate(addr, buf.len()) {
            Some((i, off)) => {
                buf.copy_from_slice(&self.regions.borrow()[i].1[off..off + buf.len()]);
                true
            }
            None => false,
        }
    }

    fn write(&self, addr: u64, bytes: &[u8]) -> bool {
        match self.locate(addr, bytes.len()) {
            Some((i, off)) => {
                self.regions.borrow_mut()[i].1[off..off + bytes.len()].copy_from_slice(bytes);
                true
            }
            None => false,
        }
    }

    fn module(&self, name: Option<&str>) -> Option<(u64, u64)> {
        match name {
            None => self.modules.first().map(|m| (m.1, m.2)),
            Some(n) => self.modules.iter().find(|m| m.0.eq_ignore_ascii_case(n)).map(|m| (m.1, m.2)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patterns_parse_and_match() {
        let p = Pattern::parse("48 8B ?? 05").unwrap();
        let hay = [0x00, 0x48, 0x8B, 0x77, 0x05, 0x48, 0x8B, 0x00, 0x05, 0x48];
        assert_eq!(p.find_all(&hay, 10), vec![1, 5]);
        assert_eq!(p.find_all(&hay, 1), vec![1]);
        assert!(Pattern::parse("?? ??").is_err());
        assert!(Pattern::parse("4G").is_err());
        assert!(Pattern::parse("123").is_err());
        // Leading wildcard: the anchor is the second byte.
        let q = Pattern::parse("? 8B").unwrap();
        assert_eq!(q.find_all(&hay, 10), vec![1, 5]);
        assert_eq!(q.find_all(&[0x8B], 10), Vec::<usize>::new());
        assert_eq!(parse_bytes("90 EB").unwrap(), vec![0x90, 0xEB]);
    }

    fn le(v: u64) -> [u8; 8] {
        v.to_le_bytes()
    }

    #[test]
    fn chains_and_rip() {
        // static at 0x1000 -> object at 0x20000; object+0x10 -> 0x30000; field at +0x8.
        let mut stat = vec![0u8; 0x20];
        stat[..8].copy_from_slice(&le(0x20000));
        let mut obj = vec![0u8; 0x20];
        obj[0x10..0x18].copy_from_slice(&le(0x30000));
        let mem = FakeMem::with(vec![(0x1000, stat), (0x20000, obj), (0x30000, vec![7u8; 0x10])]);
        assert_eq!(chain(&mem, 0x1000, &[0x10, 0x8]), Some(0x30008));
        assert_eq!(chain(&mem, 0x1000, &[]), Some(0x20000));
        assert_eq!(chain(&mem, 0x1000, &[0x18, 0x8]), None, "null pointer stops the chain");
        assert_eq!(chain(&mem, 0x9000, &[0]), None);

        // mov rax, [rip+0x100] at 0x1000: 48 8B 05 <disp32>, 7 bytes long.
        let mut code = vec![0x48, 0x8B, 0x05];
        code.extend_from_slice(&0x100i32.to_le_bytes());
        let mem = FakeMem::with(vec![(0x1000, code)]);
        assert_eq!(rip(&mem, 0x1000, 3, 7), Some(0x1107));
    }

    #[test]
    fn patches_and_flags_restore() {
        let mem = FakeMem::with(vec![(0x1000, vec![0x74, 0x10, 0x00, 0b0000_0100])]);
        let mut r = Restore::default();
        assert!(r.patch(&mem, "x", 0x1000, &[0xEB], Some(&[0x75])).unwrap_err().contains("version"));
        r.patch(&mem, "jmp", 0x1000, &[0xEB], Some(&[0x74])).unwrap();
        let mut b = [0u8; 1];
        mem.read(0x1000, &mut b);
        assert_eq!(b[0], 0xEB);
        // Patching again is fine, and doesn't overwrite the saved original.
        r.patch(&mem, "jmp", 0x1000, &[0xEB], Some(&[0x74])).unwrap();
        assert!(r.unpatch(&mem, "jmp"));
        mem.read(0x1000, &mut b);
        assert_eq!(b[0], 0x74);

        // A bit the game had set stays set when the cheat goes off.
        r.flag(&mem, "f", 0x1003, 0b100, true).unwrap();
        r.flag(&mem, "g", 0x1003, 0b001, true).unwrap();
        mem.read(0x1003, &mut b);
        assert_eq!(b[0], 0b101);
        r.flag(&mem, "f", 0x1003, 0b100, false).unwrap();
        r.flag(&mem, "g", 0x1003, 0b001, false).unwrap();
        mem.read(0x1003, &mut b);
        assert_eq!(b[0], 0b100);

        r.patch(&mem, "jmp", 0x1000, &[0xEB, 0x00], None).unwrap();
        r.restore_all(&mem);
        let mut two = [0u8; 2];
        mem.read(0x1000, &mut two);
        assert_eq!(two, [0x74, 0x10]);
    }

    #[test]
    fn flag_off_restores_at_the_saved_address() {
        // The flag moved (the game reallocated its struct) between on and off.
        let mem = FakeMem::with(vec![(0x2000, vec![0b0000_0000, 0b1111_0000])]);
        let mut r = Restore::default();
        r.flag(&mem, "f", 0x2000, 0b1, true).unwrap();
        r.flag(&mem, "f", 0x2001, 0b1, false).unwrap();
        let mut two = [0u8; 2];
        mem.read(0x2000, &mut two);
        // The original byte is back where it was taken from; the other byte is untouched.
        assert_eq!(two, [0b0000_0000, 0b1111_0000]);
    }

    #[test]
    fn image_read_skips_unreadable_pages() {
        let mem = FakeMem::with(vec![(0x10000, vec![1u8; 0x1000]), (0x12000, vec![2u8; 0x1000])]);
        let img = mem.read_image(0x10000, 0x3000);
        assert_eq!((img[0], img[0x1000], img[0x2000]), (1, 0, 2));
    }
}
