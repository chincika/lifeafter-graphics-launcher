use super::*;
pub fn decode(b: &[u8]) -> R<Vec<u8>> {
    let mut raw = vec![0; 2048 * 1024];
    let n = lz4_flex::block::decompress_into(b, &mut raw)?;
    raw.truncate(n);
    Ok(raw)
}
fn count(b: &[u8], p: &mut usize, n: usize) -> usize {
    let mut size = n;
    if n == 15 {
        loop {
            let k = b[*p];
            *p += 1;
            size += k as usize;
            if k != 255 {
                break;
            }
        }
    }
    size
}
pub fn encode(raw: &[u8], n: usize) -> R<Vec<u8>> {
    let b = lz4::block::compress(
        raw,
        Some(lz4::block::CompressionMode::HIGHCOMPRESSION(12)),
        false,
    )?;
    let mut left = n.checked_sub(b.len()).ok_or("压缩后超过原始槽位")?;
    let (mut p, mut at) = (0, 0);
    let mut parts = vec![];
    while p < b.len() {
        let start = p;
        let t = b[p];
        p += 1;
        let lit = count(&b, &mut p, (t >> 4) as usize);
        p += lit;
        at += lit;
        if p == b.len() {
            break;
        }
        let off = p;
        p += 2;
        let m = count(&b, &mut p, (t & 15) as usize) + 4;
        if lit < 14 && m <= 18 && m > 4 {
            parts.push((start, off, at, (14 - lit).min(m - 4)))
        }
        at += m
    }
    let mut extra = vec![0; parts.len()];
    while left > 0 {
        let Some((j, x)) = parts
            .iter()
            .enumerate()
            .filter(|(i, _)| extra[*i] == 0)
            .max_by_key(|(i, r)| (r.3.min(left), std::cmp::Reverse(*i)))
        else {
            return Err("压缩槽位容量不足".into());
        };
        extra[j] = x.3.min(left);
        left -= extra[j]
    }
    let mut out = Vec::with_capacity(n);
    let mut prev = 0;
    for ((start, off, at, _), x) in parts.into_iter().zip(extra) {
        if x == 0 {
            continue;
        }
        out.extend_from_slice(&b[prev..start]);
        out.push(b[start] + (x * 15) as u8);
        out.extend_from_slice(&b[start + 1..off]);
        out.extend_from_slice(&raw[at..at + x]);
        prev = off
    }
    out.extend_from_slice(&b[prev..]);
    if out.len() != n || decode(&out)? != raw {
        return Err("压缩回读失败".into());
    }
    Ok(out)
}
