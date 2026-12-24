//! Własna implementacja VCDIFF (RFC 3284) – kodowanie i dekodowanie delt bez zewnętrznego `xdelta3`.
//!
//! * Dekoder czyta także delty z `xdelta3` (nagłówek, okna, suma Adler-32, domyślna tablica kodów).
//!   Nie obsługuje kompresji wtórnej (`-S djw|lzma|fgk`) – wtedy zwraca [`SECONDARY_MSG`] (wyższa warstwa
//!   próbuje wtedy użyć zewnętrznego `xdelta3`, patrz `xdelta.rs`).
//! * Koder tworzy standardowy VCDIFF (okna 8 MiB, segment źródła do `-B`), dekodowalny przez `xdelta3`.
use crate::ctx::Ctx;
use crate::error::{Error, Result};
use std::io::{Read, Seek, SeekFrom, Write};

pub const MAGIC: [u8; 4] = [0xD6, 0xC3, 0xC4, 0x00];
pub const SECONDARY_MSG: &str = "Delta używa kompresji wtórnej xdelta (djw/lzma/fgk), której wbudowany silnik nie obsługuje.";

pub trait ReadSeek: Read + Seek {}
impl<T: Read + Seek> ReadSeek for T {}

const NEAR: usize = 4;
const SAME: usize = 3;
const T_NOOP: u8 = 0;
const T_ADD: u8 = 1;
const T_RUN: u8 = 2;
const T_COPY: u8 = 3;

#[derive(Clone, Copy, Default)]
struct Code {
    t1: u8,
    s1: u8,
    m1: u8,
    t2: u8,
    s2: u8,
    m2: u8,
}

/// Domyślna tablica kodów z RFC 3284, §5.6.
fn code_table() -> [Code; 256] {
    let mut t = [Code::default(); 256];
    t[0] = Code { t1: T_RUN, ..Default::default() };
    for s in 0..=17u8 {
        t[1 + s as usize] = Code { t1: T_ADD, s1: s, ..Default::default() };
    }
    for mode in 0..9u8 {
        let base = 19 + 16 * mode as usize;
        t[base] = Code { t1: T_COPY, m1: mode, ..Default::default() };
        for s in 4..=18u8 {
            t[base + (s as usize - 3)] = Code { t1: T_COPY, s1: s, m1: mode, ..Default::default() };
        }
    }
    for mode in 0..6u8 {
        for add in 1..=4u8 {
            for cp in 4..=6u8 {
                let idx = 163 + mode as usize * 12 + (add as usize - 1) * 3 + (cp as usize - 4);
                t[idx] = Code { t1: T_ADD, s1: add, m1: 0, t2: T_COPY, s2: cp, m2: mode };
            }
        }
    }
    for mode in 6..9u8 {
        for add in 1..=4u8 {
            let idx = 235 + (mode as usize - 6) * 4 + (add as usize - 1);
            t[idx] = Code { t1: T_ADD, s1: add, m1: 0, t2: T_COPY, s2: 4, m2: mode };
        }
    }
    for mode in 0..9u8 {
        t[247 + mode as usize] = Code { t1: T_COPY, s1: 4, m1: mode, t2: T_ADD, s2: 1, m2: 0 };
    }
    t
}

struct Cache {
    near: [usize; NEAR],
    next: usize,
    same: [usize; SAME * 256],
}

impl Cache {
    fn new() -> Self {
        Cache { near: [0; NEAR], next: 0, same: [0; SAME * 256] }
    }
    fn update(&mut self, addr: usize) {
        self.near[self.next] = addr;
        self.next = (self.next + 1) % NEAR;
        self.same[addr % (SAME * 256)] = addr;
    }
}

fn bad(msg: &str) -> Error {
    Error::msg(format!("Uszkodzona delta VCDIFF: {msg}"))
}

fn read_var(s: &[u8], pos: &mut usize) -> Result<usize> {
    let mut v: usize = 0;
    loop {
        let b = *s.get(*pos).ok_or_else(|| bad("nieoczekiwany koniec danych"))?;
        *pos += 1;
        v = v.checked_mul(128).ok_or_else(|| bad("zbyt duża liczba"))? | (b & 0x7f) as usize;
        if b & 0x80 == 0 {
            return Ok(v);
        }
    }
}

fn put_var(out: &mut Vec<u8>, mut n: usize) {
    let mut tmp = [0u8; 10];
    let mut i = 9;
    tmp[i] = (n & 0x7f) as u8;
    n >>= 7;
    while n > 0 {
        i -= 1;
        tmp[i] = ((n & 0x7f) as u8) | 0x80;
        n >>= 7;
    }
    out.extend_from_slice(&tmp[i..]);
}

fn var_len(n: usize) -> usize {
    let mut l = 1;
    let mut n = n >> 7;
    while n > 0 {
        l += 1;
        n >>= 7;
    }
    l
}

fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for chunk in data.chunks(5552) {
        for &x in chunk {
            a += x as u32;
            b += a;
        }
        a %= 65521;
        b %= 65521;
    }
    (b << 16) | a
}

fn read_stream_byte<R: Read + ?Sized>(r: &mut R) -> Result<Option<u8>> {
    let mut b = [0u8; 1];
    loop {
        match r.read(&mut b) {
            Ok(0) => return Ok(None),
            Ok(_) => return Ok(Some(b[0])),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e.into()),
        }
    }
}

fn read_stream_var<R: Read + ?Sized>(r: &mut R) -> Result<usize> {
    let mut v: usize = 0;
    loop {
        let b = read_stream_byte(r)?.ok_or_else(|| bad("nieoczekiwany koniec pliku"))?;
        v = v.checked_mul(128).ok_or_else(|| bad("zbyt duża liczba"))? | (b & 0x7f) as usize;
        if b & 0x80 == 0 {
            return Ok(v);
        }
    }
}

/// Dekoduje deltę ze strumienia `delta`. `source` jest wymagane, gdy okna odwołują się do źródła.
/// Zwraca liczbę zapisanych bajtów. `on_out(n)` – raport postępu.
pub fn decode<R: Read + ?Sized>(
    delta: &mut R,
    mut source: Option<&mut dyn ReadSeek>,
    out: &mut dyn Write,
    on_out: &mut dyn FnMut(u64),
    ctx: &Ctx,
) -> Result<u64> {
    let table = code_table();
    let mut magic = [0u8; 4];
    delta.read_exact(&mut magic).map_err(|_| bad("brak nagłówka"))?;
    if magic != MAGIC {
        return Err(bad("niepoprawny nagłówek (to nie jest VCDIFF)"));
    }
    let hdr = read_stream_byte(delta)?.ok_or_else(|| bad("brak nagłówka"))?;
    if hdr & 1 != 0 {
        let _sec_id = read_stream_byte(delta)?.ok_or_else(|| bad("brak identyfikatora kompresji wtórnej"))?;
    }
    if hdr & 2 != 0 {
        return Err(Error::msg("Delta używa własnej tablicy kodów VCDIFF – nieobsługiwane."));
    }
    if hdr & 4 != 0 {
        let n = read_stream_var(delta)?;
        let mut skip = vec![0u8; n];
        delta.read_exact(&mut skip)?;
    }
    let mut total = 0u64;
    let mut seg_cache: Option<(usize, usize, Vec<u8>)> = None;
    loop {
        ctx.check()?;
        let Some(win_ind) = read_stream_byte(delta)? else { break };
        if win_ind & 2 != 0 {
            return Err(Error::msg("Delta używa okna docelowego (VCD_TARGET) – nieobsługiwane."));
        }
        let has_src = win_ind & 1 != 0;
        let has_adler = win_ind & 4 != 0;
        let (src_len, src_pos) = if has_src { (read_stream_var(delta)?, read_stream_var(delta)?) } else { (0, 0) };
        let delta_len = read_stream_var(delta)?;
        let mut buf = vec![0u8; delta_len];
        delta.read_exact(&mut buf).map_err(|_| bad("ucięte okno"))?;
        let mut c = 0usize;
        let tgt_len = read_var(&buf, &mut c)?;
        let delta_ind = *buf.get(c).ok_or_else(|| bad("brak wskaźnika delty"))?;
        c += 1;
        if delta_ind != 0 {
            return Err(Error::msg(SECONDARY_MSG));
        }
        let add_len = read_var(&buf, &mut c)?;
        let inst_len = read_var(&buf, &mut c)?;
        let addr_len = read_var(&buf, &mut c)?;
        let mut want_adler = None;
        if has_adler {
            let b = buf.get(c..c + 4).ok_or_else(|| bad("brak sumy Adler-32"))?;
            want_adler = Some(u32::from_be_bytes([b[0], b[1], b[2], b[3]]));
            c += 4;
        }
        let end = c.checked_add(add_len + inst_len + addr_len).ok_or_else(|| bad("zły rozmiar okna"))?;
        if end > buf.len() {
            return Err(bad("sekcje okna wychodzą poza dane"));
        }
        let data = &buf[c..c + add_len];
        let inst = &buf[c + add_len..c + add_len + inst_len];
        let addr = &buf[c + add_len + inst_len..end];

        // segment źródła
        let seg: &[u8] = if has_src {
            if seg_cache.as_ref().map(|s| (s.0, s.1)) != Some((src_pos, src_len)) {
                let src = source.as_mut().ok_or_else(|| Error::msg("Delta wymaga pliku źródłowego (oryginału), a go nie podano."))?;
                src.seek(SeekFrom::Start(src_pos as u64))?;
                let mut v = vec![0u8; src_len];
                src.read_exact(&mut v).map_err(|_| Error::msg("Plik źródłowy jest krótszy, niż wymaga delta (zła wersja oryginału?)."))?;
                seg_cache = Some((src_pos, src_len, v));
            }
            &seg_cache.as_ref().unwrap().2
        } else {
            &[]
        };
        let slen = seg.len();

        let mut t: Vec<u8> = Vec::with_capacity(tgt_len);
        let mut cache = Cache::new();
        let (mut ip, mut dp, mut ap) = (0usize, 0usize, 0usize);
        while ip < inst.len() {
            let code = table[inst[ip] as usize];
            ip += 1;
            for (ty, sz, md) in [(code.t1, code.s1, code.m1), (code.t2, code.s2, code.m2)] {
                if ty == T_NOOP {
                    continue;
                }
                let size = if sz == 0 { read_var(inst, &mut ip)? } else { sz as usize };
                if t.len() + size > tgt_len {
                    return Err(bad("instrukcja przekracza rozmiar okna"));
                }
                match ty {
                    T_ADD => {
                        let s = data.get(dp..dp + size).ok_or_else(|| bad("brak danych ADD"))?;
                        t.extend_from_slice(s);
                        dp += size;
                    }
                    T_RUN => {
                        let b = *data.get(dp).ok_or_else(|| bad("brak danych RUN"))?;
                        dp += 1;
                        t.resize(t.len() + size, b);
                    }
                    _ => {
                        let here = slen + t.len();
                        let a = match md {
                            0 => read_var(addr, &mut ap)?,
                            1 => here.checked_sub(read_var(addr, &mut ap)?).ok_or_else(|| bad("zły adres HERE"))?,
                            2..=5 => cache.near[(md - 2) as usize] + read_var(addr, &mut ap)?,
                            _ => {
                                let b = *addr.get(ap).ok_or_else(|| bad("brak adresu"))? as usize;
                                ap += 1;
                                cache.same[(md as usize - 6) * 256 + b]
                            }
                        };
                        cache.update(a);
                        if a >= here {
                            return Err(bad("adres COPY poza oknem"));
                        }
                        if a + size <= slen {
                            t.extend_from_slice(&seg[a..a + size]);
                        } else if a >= slen && a - slen + size <= t.len() {
                            let from = a - slen;
                            t.extend_from_within(from..from + size);
                        } else {
                            for k in 0..size {
                                let ad = a + k;
                                let b = if ad < slen { seg[ad] } else { t[ad - slen] };
                                t.push(b);
                            }
                        }
                    }
                }
            }
        }
        if t.len() != tgt_len {
            return Err(bad("rozmiar okna po dekodowaniu się nie zgadza"));
        }
        if let Some(w) = want_adler {
            if adler32(&t) != w {
                return Err(Error::msg("Suma Adler-32 okna delty się nie zgadza (uszkodzona delta albo zły plik źródłowy)."));
            }
        }
        out.write_all(&t)?;
        total += t.len() as u64;
        on_out(t.len() as u64);
    }
    Ok(total)
}

// ---------------------------------------------------------------- koder

#[derive(Clone, Debug)]
pub struct EncodeOptions {
    /// poziom 0–9 (0 = bez wyszukiwania dopasowań – same ADD)
    pub level: u32,
    /// maks. rozmiar segmentu źródła w oknie (bajty) – odpowiednik `-B`
    pub src_window: usize,
    /// rozmiar okna docelowego (domyślnie 8 MiB jak w xdelta3)
    pub window: usize,
    /// dołącz sumę Adler-32 okna (domyślnie tak, jak xdelta3 bez `-n`)
    pub adler: bool,
}

impl Default for EncodeOptions {
    fn default() -> Self {
        EncodeOptions { level: 6, src_window: 64 << 20, window: 8 << 20, adler: true }
    }
}

const B: usize = 16;
const PRIME: u32 = 0x0100_0193;

struct Sections {
    data: Vec<u8>,
    inst: Vec<u8>,
    addr: Vec<u8>,
    cache: Cache,
}

impl Sections {
    fn add(&mut self, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        if bytes.len() <= 17 {
            self.inst.push(1 + bytes.len() as u8);
        } else {
            self.inst.push(1);
            put_var(&mut self.inst, bytes.len());
        }
        self.data.extend_from_slice(bytes);
    }
    fn copy(&mut self, size: usize, addr: usize, here: usize) {
        // wybór trybu adresowania
        let mut best_mode = 0u8;
        let mut best_len = var_len(addr);
        let mut best_val = addr;
        let same_slot = addr % (SAME * 256);
        if self.cache.same[same_slot] == addr {
            best_mode = 6 + (same_slot / 256) as u8;
            best_val = same_slot % 256;
        } else {
            let hl = var_len(here - addr);
            if hl < best_len {
                best_mode = 1;
                best_len = hl;
                best_val = here - addr;
            }
            for k in 0..NEAR {
                if addr >= self.cache.near[k] {
                    let d = addr - self.cache.near[k];
                    let l = var_len(d);
                    if l < best_len {
                        best_mode = 2 + k as u8;
                        best_len = l;
                        best_val = d;
                    }
                }
            }
        }
        let base = 19 + 16 * best_mode as usize;
        if (4..=18).contains(&size) {
            self.inst.push((base + size - 3) as u8);
        } else {
            self.inst.push(base as u8);
            put_var(&mut self.inst, size);
        }
        if best_mode >= 6 {
            self.addr.push(best_val as u8);
        } else {
            put_var(&mut self.addr, best_val);
        }
        self.cache.update(addr);
    }
}

#[inline]
fn slot(h: u32, bits: u32) -> usize {
    (h.wrapping_mul(0x9E37_79B1) >> (32 - bits)) as usize
}

fn hash_block(b: &[u8]) -> u32 {
    let mut h = 0u32;
    for &x in &b[..B] {
        h = h.wrapping_mul(PRIME).wrapping_add(x as u32 + 1);
    }
    h
}

fn pow_b() -> u32 {
    let mut p = 1u32;
    for _ in 0..B - 1 {
        p = p.wrapping_mul(PRIME);
    }
    p
}

fn bits_for(n: usize) -> u32 {
    let mut bits = 10;
    while (1usize << bits) < n.saturating_mul(2) && bits < 24 {
        bits += 1;
    }
    bits
}

fn stride_for(level: u32) -> usize {
    match level {
        0 | 1 => 32,
        2 => 24,
        3 => 16,
        4 => 12,
        5 => 8,
        6 => 6,
        7 => 4,
        8 => 2,
        _ => 1,
    }
}

struct SrcIndex {
    pos: usize,
    data: Vec<u8>,
    tab: Vec<u32>,
    bits: u32,
}

fn common_prefix(a: &[u8], b: &[u8]) -> usize {
    let n = a.len().min(b.len());
    let mut i = 0;
    while i + 8 <= n {
        let x = u64::from_le_bytes(a[i..i + 8].try_into().unwrap());
        let y = u64::from_le_bytes(b[i..i + 8].try_into().unwrap());
        if x != y {
            return i + ((x ^ y).trailing_zeros() / 8) as usize;
        }
        i += 8;
    }
    while i < n && a[i] == b[i] {
        i += 1;
    }
    i
}

fn build_src_index(pos: usize, data: Vec<u8>, stride: usize) -> SrcIndex {
    let count = if data.len() >= B { (data.len() - B) / stride + 1 } else { 0 };
    let bits = bits_for(count);
    let mut tab = vec![0u32; 1usize << bits];
    let mut p = 0;
    while p + B <= data.len() {
        tab[slot(hash_block(&data[p..]), bits)] = p as u32 + 1;
        p += stride;
    }
    SrcIndex { pos, data, tab, bits }
}

/// Koduje jedno okno: zwraca sekcje (data, inst, addr).
fn encode_window(src: &[u8], src_tab: Option<(&[u32], u32)>, t: &[u8], level: u32) -> Sections {
    let mut sec = Sections { data: vec![], inst: vec![], addr: vec![], cache: Cache::new() };
    let n = t.len();
    if level == 0 || n < B {
        sec.add(t);
        return sec;
    }
    let slen = src.len();
    let stride = stride_for(level);
    let tbits = bits_for(n / stride + 1);
    let mut tab_t = vec![0u32; 1usize << tbits];
    let pow = pow_b();
    let mut i = 0usize;
    let mut pend = 0usize;
    let mut h = hash_block(t);
    let byte_at = |a: usize| -> u8 {
        if a < slen {
            src[a]
        } else {
            t[a - slen]
        }
    };
    while i + B <= n {
        let mut best_len = 0usize;
        let mut best_addr = 0usize;
        if let Some((tab, bits)) = src_tab {
            let p = tab[slot(h, bits)] as usize;
            if p > 0 {
                let p = p - 1;
                if p + B <= slen && src[p..p + B] == t[i..i + B] {
                    let l = B + common_prefix(&src[p + B..], &t[i + B..]);
                    best_len = l;
                    best_addr = p;
                }
            }
        }
        let tslot = slot(h, tbits);
        let q = tab_t[tslot] as usize;
        if q > 0 {
            let q = q - 1;
            if q < i && t[q..q + B] == t[i..i + B] {
                let mut l = B;
                while i + l < n && t[q + l] == t[i + l] {
                    l += 1;
                }
                if l > best_len {
                    best_len = l;
                    best_addr = slen + q;
                }
            }
        }
        if best_len >= B {
            let mut start = i;
            let mut addr = best_addr;
            let mut len = best_len;
            while start > pend && addr > 0 && byte_at(addr - 1) == t[start - 1] {
                start -= 1;
                addr -= 1;
                len += 1;
            }
            sec.add(&t[pend..start]);
            sec.copy(len, addr, slen + start);
            let end = start + len;
            // zaindeksuj pominięty obszar (co `stride` bajtów)
            let mut p = i.div_ceil(stride) * stride;
            while p < end && p + B <= n {
                tab_t[slot(hash_block(&t[p..]), tbits)] = p as u32 + 1;
                p += stride;
            }
            i = end;
            pend = end;
            if i + B <= n {
                h = hash_block(&t[i..]);
            }
            continue;
        }
        if i % stride == 0 {
            tab_t[tslot] = i as u32 + 1;
        }
        if i + B < n {
            h = h
                .wrapping_sub((t[i] as u32 + 1).wrapping_mul(pow))
                .wrapping_mul(PRIME)
                .wrapping_add(t[i + B] as u32 + 1);
        }
        i += 1;
    }
    sec.add(&t[pend..]);
    sec
}

fn read_full<R: Read + ?Sized>(r: &mut R, buf: &mut [u8]) -> Result<usize> {
    let mut got = 0;
    while got < buf.len() {
        match r.read(&mut buf[got..]) {
            Ok(0) => break,
            Ok(n) => got += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(got)
}

/// Koduje deltę: `target` → `out`. `source` (z długością `src_len`) jest opcjonalne.
/// `on_in(n)` – bajty odczytane z pliku docelowego. Zwraca liczbę bajtów delty.
pub fn encode(
    mut source: Option<&mut dyn ReadSeek>,
    src_len: u64,
    target: &mut dyn Read,
    tgt_len: u64,
    out: &mut dyn Write,
    o: &EncodeOptions,
    ctx: &Ctx,
    on_in: &mut dyn FnMut(u64),
) -> Result<u64> {
    out.write_all(&MAGIC)?;
    out.write_all(&[0])?;
    let mut written = 5u64;
    let win = o.window.max(1 << 16);
    let src_win = o.src_window.max(1 << 20);
    let src_len = if source.is_some() { src_len as usize } else { 0 };
    let stride = stride_for(o.level);
    let mut index: Option<SrcIndex> = None;
    let mut buf = vec![0u8; win];
    let mut tpos: u64 = 0;
    loop {
        ctx.check()?;
        let got = read_full(target, &mut buf)?;
        if got == 0 {
            break;
        }
        on_in(got as u64);
        let t = &buf[..got];
        // segment źródła (przy dużym źródle – okno wokół proporcjonalnej pozycji)
        let (seg_pos, seg_len) = if src_len == 0 {
            (0, 0)
        } else if src_len <= src_win {
            (0, src_len)
        } else {
            let frac = if tgt_len > 0 { tpos as f64 / tgt_len as f64 } else { 0.0 };
            let at = (frac * src_len as f64) as usize;
            let start = at.saturating_sub(src_win / 16).min(src_len - src_win);
            ((start / 4096) * 4096, src_win.min(src_len - (start / 4096) * 4096))
        };
        if seg_len > 0 && index.as_ref().map(|x| (x.pos, x.data.len())) != Some((seg_pos, seg_len)) {
            let s = source.as_mut().unwrap();
            s.seek(SeekFrom::Start(seg_pos as u64))?;
            let mut v = vec![0u8; seg_len];
            s.read_exact(&mut v)?;
            index = Some(if o.level == 0 { SrcIndex { pos: seg_pos, data: v, tab: vec![], bits: 10 } } else { build_src_index(seg_pos, v, stride) });
        }
        let (sdata, stab): (&[u8], Option<(&[u32], u32)>) = match (&index, seg_len > 0) {
            (Some(ix), true) if o.level > 0 => (&ix.data, Some((&ix.tab, ix.bits))),
            (Some(ix), true) => (&ix.data, None),
            _ => (&[], None),
        };
        let sec = encode_window(sdata, stab, t, o.level);
        // składanie okna
        let mut body: Vec<u8> = Vec::with_capacity(sec.data.len() + sec.inst.len() + sec.addr.len() + 32);
        put_var(&mut body, t.len());
        body.push(0);
        put_var(&mut body, sec.data.len());
        put_var(&mut body, sec.inst.len());
        put_var(&mut body, sec.addr.len());
        if o.adler {
            body.extend_from_slice(&adler32(t).to_be_bytes());
        }
        body.extend_from_slice(&sec.data);
        body.extend_from_slice(&sec.inst);
        body.extend_from_slice(&sec.addr);
        let mut hdr: Vec<u8> = vec![(if seg_len > 0 { 1 } else { 0 }) | (if o.adler { 4 } else { 0 })];
        if seg_len > 0 {
            put_var(&mut hdr, seg_len);
            put_var(&mut hdr, seg_pos);
        }
        put_var(&mut hdr, body.len());
        out.write_all(&hdr)?;
        out.write_all(&body)?;
        written += (hdr.len() + body.len()) as u64;
        tpos += got as u64;
    }
    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn rnd(n: usize, seed: u64) -> Vec<u8> {
        let mut s = seed;
        (0..n)
            .map(|_| {
                s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                (s >> 33) as u8
            })
            .collect()
    }

    fn roundtrip(src: &[u8], tgt: &[u8], level: u32) -> usize {
        let ctx = Ctx::headless();
        let mut delta = vec![];
        let o = EncodeOptions { level, window: 1 << 16, ..Default::default() };
        let mut sc = Cursor::new(src.to_vec());
        let mut tc = Cursor::new(tgt.to_vec());
        encode(Some(&mut sc), src.len() as u64, &mut tc, tgt.len() as u64, &mut delta, &o, &ctx, &mut |_| {}).unwrap();
        let mut out = vec![];
        let mut sc = Cursor::new(src.to_vec());
        let n = decode(&mut Cursor::new(&delta), Some(&mut sc), &mut out, &mut |_| {}, &ctx).unwrap();
        assert_eq!(n as usize, tgt.len());
        assert!(out == tgt, "wynik różni się od celu (poziom {level})");
        delta.len()
    }

    #[test]
    fn roundtrip_levels() {
        let src = rnd(300_000, 1);
        let mut tgt = src.clone();
        tgt[1000] ^= 0xff;
        tgt.splice(50_000..50_000, rnd(5000, 2));
        tgt.drain(200_000..201_000);
        tgt.extend(rnd(777, 3));
        for level in [0, 1, 3, 6, 9] {
            let d = roundtrip(&src, &tgt, level);
            if level > 0 {
                assert!(d < 20_000, "delta za duża: {d} (poziom {level})");
            }
        }
    }

    #[test]
    fn edge_cases() {
        roundtrip(&[], &rnd(1000, 4), 6);
        roundtrip(&rnd(1000, 5), &[], 6);
        roundtrip(&rnd(10, 6), &rnd(10, 7), 6);
        let zeros = vec![0u8; 100_000];
        let d = roundtrip(&[], &zeros, 6);
        assert!(d < 1000, "powtórzenia powinny się kompresować: {d}");
    }

    #[test]
    fn source_window_smaller_than_source() {
        let src = rnd(5 << 20, 9);
        let mut tgt = src.clone();
        tgt[3 << 20] ^= 1;
        let ctx = Ctx::headless();
        let mut delta = vec![];
        let o = EncodeOptions { level: 6, window: 1 << 20, src_window: 2 << 20, adler: true };
        encode(Some(&mut Cursor::new(src.clone())), src.len() as u64, &mut Cursor::new(tgt.clone()), tgt.len() as u64, &mut delta, &o, &ctx, &mut |_| {}).unwrap();
        let mut out = vec![];
        decode(&mut Cursor::new(&delta), Some(&mut Cursor::new(src)), &mut out, &mut |_| {}, &ctx).unwrap();
        assert!(out == tgt);
        assert!(delta.len() < 200_000, "{}", delta.len());
    }
}
