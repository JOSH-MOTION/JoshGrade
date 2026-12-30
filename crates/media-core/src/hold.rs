//! Still pictures in a .mov, stored once.
//!
//! A caption stays on the screen, unmoving, for most of its time. ffmpeg writes those pictures
//! once with a long duration; editors want a steady frame rate. So the sample tables at the end
//! of the file are written again: one entry for every frame, with the repeats pointing at the same
//! picture data. The film is steady and complete, and the file stays small.
use std::fs::OpenOptions;
use std::io::{Error, ErrorKind, Read, Result, Seek, SeekFrom, Write};
use std::path::Path;

fn bad(why: &str) -> Error {
    Error::new(ErrorKind::InvalidData, format!("Couldn't finish the captions video ({why})."))
}
fn u32_at(b: &[u8], i: usize) -> Result<u32> {
    b.get(i..i + 4).map(|x| u32::from_be_bytes(x.try_into().unwrap())).ok_or_else(|| bad("short table"))
}
fn u64_at(b: &[u8], i: usize) -> Result<u64> {
    Ok(((u32_at(b, i)? as u64) << 32) | u32_at(b, i + 4)? as u64)
}

/// The boxes inside `b`: name and contents.
fn boxes(b: &[u8]) -> Result<Vec<([u8; 4], &[u8])>> {
    let (mut v, mut i) = (Vec::new(), 0);
    while i + 8 <= b.len() {
        let n = u32_at(b, i)? as usize;
        if n < 8 || i + n > b.len() {
            return Err(bad("box size"));
        }
        v.push((b[i + 4..i + 8].try_into().unwrap(), &b[i + 8..i + n]));
        i += n;
    }
    Ok(v)
}
fn find<'a>(b: &'a [u8], path: &[&[u8; 4]]) -> Result<&'a [u8]> {
    path.iter().try_fold(b, |b, name| boxes(b)?.into_iter().find(|x| &x.0 == *name).map(|x| x.1).ok_or_else(|| bad("missing table")))
}
fn boxed(name: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut v = ((body.len() + 8) as u32).to_be_bytes().to_vec();
    v.extend_from_slice(name);
    v.extend_from_slice(body);
    v
}
/// A duration inside a header box: 4 bytes at `short`, or 8 at `long` in the newer version.
fn put(b: &[u8], short: usize, long: usize, to: u64) -> Result<Vec<u8>> {
    let mut v = b.to_vec();
    match b.first() {
        Some(1) if v.len() >= long + 8 => v[long..long + 8].copy_from_slice(&to.to_be_bytes()),
        Some(0) if v.len() >= short + 4 => v[short..short + 4].copy_from_slice(&u32::try_from(to).unwrap_or(u32::MAX).to_be_bytes()),
        _ => return Err(bad("header")),
    }
    Ok(v)
}

struct Tables {
    stts: Vec<u8>,
    stsz: Vec<u8>,
    stsc: Vec<u8>,
    chunks: (&'static [u8; 4], Vec<u8>),
    media: u64,
    movie: u64,
}

fn rebuild(b: &[u8], t: &Tables) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(b.len());
    for (name, body) in boxes(b)? {
        let new = match &name {
            b"trak" | b"mdia" | b"minf" | b"stbl" | b"edts" => rebuild(body, t)?,
            b"mvhd" => put(body, 16, 24, t.movie)?,
            b"tkhd" => put(body, 20, 28, t.movie)?,
            b"mdhd" => put(body, 16, 24, t.media)?,
            b"elst" if u32_at(body, 4)? == 1 => put(body, 8, 8, t.movie)?,
            b"stts" => t.stts.clone(),
            b"stsz" => t.stsz.clone(),
            b"stsc" => t.stsc.clone(),
            b"stco" | b"co64" => {
                out.extend(boxed(t.chunks.0, &t.chunks.1));
                continue;
            }
            b"stss" | b"ctts" | b"sdtp" => continue,
            _ => body.to_vec(),
        };
        out.extend(boxed(&name, &new));
    }
    Ok(out)
}

/// Turns a .mov with one video track whose pictures last as long as they need into one with
/// `frames` frames of the same length, without storing any picture twice. `per` is the length of
/// a frame in the track's own time.
pub fn steady(path: &Path, frames: usize, per: u32) -> Result<()> {
    let mut f = OpenOptions::new().read(true).write(true).open(path)?;
    let end = f.metadata()?.len();
    // find the tables
    let (mut at, mut moov) = (0u64, None);
    while at + 8 <= end {
        let mut h = [0u8; 16];
        f.seek(SeekFrom::Start(at))?;
        let got = f.read(&mut h)?;
        let n = match u32_at(&h, 0)? {
            1 if got == 16 => u64_at(&h, 8)?,
            0 => end - at,
            n => n as u64,
        };
        if n < 8 {
            return Err(bad("box size"));
        }
        if &h[4..8] == b"moov" {
            moov = Some((at, n));
        }
        at += n;
    }
    let (start, len) = moov.ok_or_else(|| bad("no tables"))?;
    let mut b = vec![0u8; (len - 8) as usize];
    f.seek(SeekFrom::Start(start + 8))?;
    f.read_exact(&mut b)?;

    let stbl = find(&b, &[b"trak", b"mdia", b"minf", b"stbl"])?;
    let (stts, stsz, stsc) = (find(stbl, &[b"stts"])?, find(stbl, &[b"stsz"])?, find(stbl, &[b"stsc"])?);
    let offsets: Vec<u64> = match find(stbl, &[b"stco"]) {
        Ok(c) => (0..u32_at(c, 4)? as usize).map(|i| Ok(u32_at(c, 8 + i * 4)? as u64)).collect::<Result<_>>()?,
        Err(_) => {
            let c = find(stbl, &[b"co64"])?;
            (0..u32_at(c, 4)? as usize).map(|i| u64_at(c, 8 + i * 8)).collect::<Result<_>>()?
        }
    };
    // when each stored picture starts, how big it is and where it lies
    let (same, count) = (u32_at(stsz, 4)?, u32_at(stsz, 8)? as usize);
    let sizes: Vec<u32> = (0..count).map(|i| if same > 0 { Ok(same) } else { u32_at(stsz, 12 + i * 4) }).collect::<Result<_>>()?;
    let mut starts = Vec::with_capacity(count);
    let mut t = 0u64;
    for i in 0..u32_at(stts, 4)? as usize {
        let (n, d) = (u32_at(stts, 8 + i * 8)?, u32_at(stts, 12 + i * 8)?);
        for _ in 0..n {
            starts.push(((t + per as u64 / 2) / per as u64) as usize);
            t += d as u64;
        }
    }
    let runs = (0..u32_at(stsc, 4)? as usize).map(|i| Ok((u32_at(stsc, 8 + i * 12)? as usize, u32_at(stsc, 12 + i * 12)? as usize))).collect::<Result<Vec<_>>>()?;
    let mut places = Vec::with_capacity(count);
    for (c, &o) in offsets.iter().enumerate() {
        let n = runs.iter().rev().find(|r| r.0 <= c + 1).ok_or_else(|| bad("chunks"))?.1;
        let mut o = o;
        for _ in 0..n {
            if places.len() < count {
                places.push(o);
                o += sizes[places.len() - 1] as u64;
            }
        }
    }
    if count == 0 || starts.len() != count || places.len() != count || starts[0] != 0 {
        return Err(bad("pictures"));
    }
    // one entry for every frame
    let mut k = 0;
    let which: Vec<usize> = (0..frames)
        .map(|i| {
            while k + 1 < count && starts[k + 1] <= i {
                k += 1;
            }
            k
        })
        .collect();
    let be = |v: &[u32]| v.iter().flat_map(|x| x.to_be_bytes()).collect::<Vec<u8>>();
    let far = places.iter().any(|&p| p > u32::MAX as u64);
    let chunks = if far {
        (b"co64", [be(&[0, frames as u32]), which.iter().flat_map(|&k| places[k].to_be_bytes()).collect()].concat())
    } else {
        (b"stco", [be(&[0, frames as u32]), which.iter().flat_map(|&k| (places[k] as u32).to_be_bytes()).collect()].concat())
    };
    let media = frames as u64 * per as u64;
    let (mv, md) = (find(&b, &[b"mvhd"])?, find(&b, &[b"trak", b"mdia", b"mdhd"])?);
    let scale = |h: &[u8]| u32_at(h, if h.first() == Some(&1) { 20 } else { 12 });
    let tables = Tables {
        stts: be(&[0, 1, frames as u32, per]),
        stsz: [be(&[0, 0, frames as u32]), be(&which.iter().map(|&k| sizes[k]).collect::<Vec<_>>())].concat(),
        stsc: be(&[0, 1, 1, 1, 1]),
        chunks,
        media,
        movie: (media as f64 * scale(mv)? as f64 / scale(md)?.max(1) as f64).round() as u64,
    };
    let new = boxed(b"moov", &rebuild(&b, &tables)?);
    // the new tables go last; the old ones, if they came first, become unused space
    let last = start + len == end;
    f.seek(SeekFrom::Start(if last { start } else { end }))?;
    f.write_all(&new)?;
    f.set_len(if last { start } else { end } + new.len() as u64)?;
    if !last {
        f.seek(SeekFrom::Start(start + 4))?;
        f.write_all(b"free")?;
    }
    f.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn film(chunk: &[(u32, u32)], stts: &[(u32, u32)], sizes: &[u32]) -> Vec<u8> {
        let be = |v: &[u32]| v.iter().flat_map(|x| x.to_be_bytes()).collect::<Vec<u8>>();
        let mut data = Vec::new();
        for (i, n) in sizes.iter().enumerate() {
            data.extend(std::iter::repeat_n(b'a' + i as u8, *n as usize));
        }
        let head = boxed(b"ftyp", b"qt  \0\0\0\0qt  ");
        let base = head.len() as u32 + 8;
        let stbl = [
            boxed(b"stsd", &be(&[0, 0])),
            boxed(b"stts", &[be(&[0, stts.len() as u32]), stts.iter().flat_map(|x| be(&[x.0, x.1])).collect()].concat()),
            boxed(b"stsc", &[be(&[0, chunk.len() as u32]), chunk.iter().enumerate().flat_map(|(i, x)| be(&[i as u32 + 1, x.1, 1])).collect()].concat()),
            boxed(b"stsz", &[be(&[0, 0, sizes.len() as u32]), be(sizes)].concat()),
            boxed(b"stco", &[be(&[0, chunk.len() as u32]), chunk.iter().flat_map(|x| be(&[base + x.0])).collect()].concat()),
        ]
        .concat();
        let mdia = [boxed(b"mdhd", &be(&[0, 0, 0, 50000, 9, 0])), boxed(b"minf", &boxed(b"stbl", &stbl))].concat();
        let trak = [boxed(b"tkhd", &be(&[0, 0, 0, 1, 0, 9, 0])), boxed(b"edts", &boxed(b"elst", &be(&[0, 1, 9, 0, 65536]))), boxed(b"mdia", &mdia)].concat();
        let moov = [boxed(b"mvhd", &be(&[0, 0, 0, 1000, 9, 0])), boxed(b"trak", &trak)].concat();
        [head, boxed(b"mdat", &data), boxed(b"moov", &moov)].concat()
    }

    #[test]
    fn tables_that_come_first() {
        let p = std::env::temp_dir().join(format!("jg-hold-a-{}.mov", std::process::id()));
        let b = film(&[(0, 2), (30, 1)], &[(1, 4000), (1, 1000), (1, 1000)], &[10, 20, 5]);
        let (head, rest) = b.split_at(20);
        let (mdat, moov) = rest.split_at(43);
        // same places as before: the space the tables take is not counted in this little film
        std::fs::write(&p, [head, moov, mdat].concat()).unwrap();
        steady(&p, 10, 1000).unwrap();
        let b = std::fs::read(&p).unwrap();
        let names: Vec<_> = boxes(&b).unwrap().iter().map(|x| x.0).collect();
        assert_eq!(names, [*b"ftyp", *b"free", *b"mdat", *b"moov"]);
        assert_eq!(u32_at(find(&b, &[b"moov", b"trak", b"mdia", b"minf", b"stbl", b"stco"]).unwrap(), 4).unwrap(), 10);
        std::fs::remove_file(&p).unwrap();
    }

    #[test]
    fn every_frame_is_there_and_no_picture_twice() {
        let p = std::env::temp_dir().join(format!("jg-hold-{}.mov", std::process::id()));
        // three pictures in two chunks, on the screen for 4, 1 and 5 frames of 1000
        std::fs::write(&p, film(&[(0, 2), (30, 1)], &[(1, 4000), (1, 1000), (1, 1000)], &[10, 20, 5])).unwrap();
        let before = std::fs::metadata(&p).unwrap().len();
        steady(&p, 10, 1000).unwrap();
        let b = std::fs::read(&p).unwrap();
        assert!(b.len() as u64 - before < 120);
        let moov = find(&b, &[b"moov"]).unwrap();
        let t = |n: &[u8; 4]| find(moov, &[b"trak", b"mdia", b"minf", b"stbl", n]).unwrap().to_vec();
        assert_eq!(u32_at(&t(b"stts"), 8).unwrap(), 10);
        let (z, c) = (t(b"stsz"), t(b"stco"));
        let seen: String = (0..10).map(|i| { let (n, o) = (u32_at(&z, 12 + i * 4).unwrap() as usize, u32_at(&c, 8 + i * 4).unwrap() as usize); assert!(b[o..o + n].iter().all(|x| *x == b[o])); b[o] as char }).collect();
        assert_eq!(seen, "aaaabccccc");
        assert_eq!(u32_at(find(moov, &[b"mvhd"]).unwrap(), 16).unwrap(), 200);
        assert_eq!(u32_at(find(moov, &[b"trak", b"mdia", b"mdhd"]).unwrap(), 16).unwrap(), 10000);
        assert_eq!(u32_at(find(moov, &[b"trak", b"edts", b"elst"]).unwrap(), 8).unwrap(), 200);
        std::fs::remove_file(&p).unwrap();
    }
}
