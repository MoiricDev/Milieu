//! Minimal zero-dependency pure-Rust QR Code encoder (ISO/IEC 18004)
//! supporting byte mode, Error Correction Level L, Versions 1–6 (up to 134 bytes),
//! rendered as compact Unicode half-blocks for terminal scanning.

// (size, data_codewords, ec_per_block, blocks, alignment_centers)
const VERSIONS_L: [(usize, usize, usize, usize, &[usize]); 6] = [
    (21, 19, 7, 1, &[]),
    (25, 34, 10, 1, &[6, 18]),
    (29, 55, 15, 1, &[6, 22]),
    (33, 80, 20, 1, &[6, 26]),
    (37, 108, 26, 1, &[6, 30]),
    (41, 136, 18, 2, &[6, 34]),
];

/// Encodes `payload` into a QR matrix (Versions 1–6, Level L) and renders it as
/// Unicode half-blocks (`▀`, `▄`, `█`, space) suitable for dark-background terminals.
#[must_use]
pub fn render_terminal_qr(payload: &str) -> Option<String> {
    let bytes = payload.as_bytes();
    let &(size, data_cw, ec_pb, blocks, align) =
        VERSIONS_L.iter().find(|v| bytes.len() + 2 <= v.1)?;
    let codewords = encode_codewords(bytes, data_cw, ec_pb, blocks);
    let best = build_best_matrix(&codewords, size, align);
    Some(format_half_blocks(&best, size, 2))
}

fn encode_codewords(bytes: &[u8], data_cw: usize, ec_pb: usize, blocks: usize) -> Vec<u8> {
    let mut bits = Vec::with_capacity(data_cw * 8 + 16);
    push_bits(&mut bits, 0b0100, 4);
    push_bits(&mut bits, bytes.len() as u32, 8);
    for &b in bytes {
        push_bits(&mut bits, u32::from(b), 8);
    }
    let term = (data_cw * 8 - bits.len()).min(4);
    push_bits(&mut bits, 0, term);
    while !bits.len().is_multiple_of(8) {
        bits.push(false);
    }
    let mut data: Vec<u8> = bits
        .chunks(8)
        .map(|c| c.iter().fold(0u8, |acc, &b| (acc << 1) | u8::from(b)))
        .collect();
    let pads = [0xECu8, 0x11u8];
    let mut pi = 0usize;
    while data.len() < data_cw {
        data.push(pads[pi % 2]);
        pi += 1;
    }
    let block_len = data_cw / blocks;
    let data_blocks: Vec<&[u8]> = (0..blocks)
        .map(|b| &data[b * block_len..(b + 1) * block_len])
        .collect();
    let ec_blocks: Vec<Vec<u8>> = data_blocks.iter().map(|b| rs_compute(b, ec_pb)).collect();
    let mut out = Vec::with_capacity(data_cw + blocks * ec_pb);
    for i in 0..block_len {
        for block in &data_blocks {
            out.push(block[i]);
        }
    }
    for i in 0..ec_pb {
        for ec in &ec_blocks {
            out.push(ec[i]);
        }
    }
    out
}

fn push_bits(out: &mut Vec<bool>, val: u32, count: usize) {
    for i in (0..count).rev() {
        out.push(((val >> i) & 1) != 0);
    }
}

fn gf_mul(mut a: u8, mut b: u8) -> u8 {
    let mut res = 0u8;
    for _ in 0..8 {
        if (b & 1) != 0 {
            res ^= a;
        }
        let carry = (a & 0x80) != 0;
        a <<= 1;
        if carry {
            a ^= 0x1D;
        }
        b >>= 1;
    }
    res
}

fn rs_compute(data: &[u8], ec_len: usize) -> Vec<u8> {
    let mut poly = vec![0u8; ec_len + 1];
    poly[0] = 1;
    let mut root = 1u8;
    for i in 0..ec_len {
        for j in (0..=i).rev() {
            poly[j + 1] ^= gf_mul(poly[j], root);
        }
        root = gf_mul(root, 2);
    }
    let mut rem = vec![0u8; ec_len];
    for &b in data {
        let factor = b ^ rem[0];
        rem.rotate_left(1);
        rem[ec_len - 1] = 0;
        for (slot, &g) in rem.iter_mut().zip(poly[1..].iter()) {
            *slot ^= gf_mul(g, factor);
        }
    }
    rem
}

fn build_best_matrix(codewords: &[u8], n: usize, align: &[usize]) -> Vec<bool> {
    let mut base = vec![false; n * n];
    let mut reserved = vec![false; n * n];

    place_finder(&mut base, &mut reserved, n, 0, 0);
    place_finder(&mut base, &mut reserved, n, n - 7, 0);
    place_finder(&mut base, &mut reserved, n, 0, n - 7);
    for i in 8..(n - 8) {
        let dark = i % 2 == 0;
        set_mod(&mut base, &mut reserved, n, i, 6, dark);
        set_mod(&mut base, &mut reserved, n, 6, i, dark);
    }
    for &cy in align {
        for &cx in align {
            if !reserved[cy * n + cx] {
                place_alignment(&mut base, &mut reserved, n, cx, cy);
            }
        }
    }
    for i in 0..9 {
        if i != 6 {
            reserved[8 * n + i] = true;
            reserved[i * n + 8] = true;
        }
    }
    for i in 0..8 {
        reserved[8 * n + (n - 1 - i)] = true;
        reserved[(n - 1 - i) * n + 8] = true;
    }
    set_mod(&mut base, &mut reserved, n, 8, n - 8, true);
    place_data(&mut base, &reserved, n, codewords);

    let mut best = Vec::new();
    let mut best_score = u32::MAX;
    for mask in 0u8..8 {
        let mut cand = base.clone();
        for y in 0..n {
            for x in 0..n {
                if !reserved[y * n + x] && mask_bit(mask, x, y) {
                    cand[y * n + x] = !cand[y * n + x];
                }
            }
        }
        place_format_info(&mut cand, n, mask);
        let score = penalty_score(&cand, n);
        if score < best_score {
            best_score = score;
            best = cand;
        }
    }
    best
}

fn set_mod(base: &mut [bool], reserved: &mut [bool], n: usize, x: usize, y: usize, dark: bool) {
    base[y * n + x] = dark;
    reserved[y * n + x] = true;
}

fn place_finder(base: &mut [bool], reserved: &mut [bool], n: usize, ox: usize, oy: usize) {
    for dy in -1i32..=7 {
        for dx in -1i32..=7 {
            let (x, y) = (ox as i32 + dx, oy as i32 + dy);
            if x < 0 || y < 0 || x >= n as i32 || y >= n as i32 {
                continue;
            }
            let dark = (0..=6).contains(&dx)
                && (0..=6).contains(&dy)
                && (dx == 0
                    || dx == 6
                    || dy == 0
                    || dy == 6
                    || ((2..=4).contains(&dx) && (2..=4).contains(&dy)));
            set_mod(base, reserved, n, x as usize, y as usize, dark);
        }
    }
}

fn place_alignment(base: &mut [bool], reserved: &mut [bool], n: usize, cx: usize, cy: usize) {
    for dy in -2i32..=2 {
        for dx in -2i32..=2 {
            let dark = dx.abs() == 2 || dy.abs() == 2 || (dx == 0 && dy == 0);
            set_mod(
                base,
                reserved,
                n,
                (cx as i32 + dx) as usize,
                (cy as i32 + dy) as usize,
                dark,
            );
        }
    }
}

fn place_data(base: &mut [bool], reserved: &[bool], n: usize, codewords: &[u8]) {
    let mut bit_idx = 0usize;
    let total_bits = codewords.len() * 8;
    let mut right = n as i32 - 1;
    let mut upward = true;
    while right >= 1 {
        if right == 6 {
            right -= 1;
        }
        for step in 0..n {
            let y = if upward { n - 1 - step } else { step };
            for col_off in 0..2 {
                let x = (right - col_off) as usize;
                if !reserved[y * n + x] {
                    base[y * n + x] = bit_idx < total_bits
                        && ((codewords[bit_idx / 8] >> (7 - (bit_idx % 8))) & 1) != 0;
                    bit_idx += 1;
                }
            }
        }
        upward = !upward;
        right -= 2;
    }
}

fn mask_bit(mask: u8, x: usize, y: usize) -> bool {
    match mask {
        0 => (x + y).is_multiple_of(2),
        1 => y.is_multiple_of(2),
        2 => x.is_multiple_of(3),
        3 => (x + y).is_multiple_of(3),
        4 => ((y / 2) + (x / 3)).is_multiple_of(2),
        5 => ((x * y) % 2) + ((x * y) % 3) == 0,
        6 => (((x * y) % 2) + ((x * y) % 3)).is_multiple_of(2),
        _ => (((x + y) % 2) + ((x * y) % 3)).is_multiple_of(2),
    }
}

fn place_format_info(mat: &mut [bool], n: usize, mask: u8) {
    let data = (0b01u32 << 3) | u32::from(mask); // Level L = 0b01
    let mut rem = data << 10;
    for i in (0..5).rev() {
        if ((rem >> (i + 10)) & 1) != 0 {
            rem ^= 0x537u32 << i;
        }
    }
    let bits = ((data << 10) | rem) ^ 0x5412u32;
    let b = |i: usize| ((bits >> i) & 1) != 0;
    for i in 0..6 {
        mat[8 * n + i] = b(14 - i);
        mat[(5 - i) * n + 8] = b(5 - i);
    }
    mat[8 * n + 7] = b(8);
    mat[8 * n + 8] = b(7);
    mat[7 * n + 8] = b(6);
    for i in 0..7 {
        mat[(n - 1 - i) * n + 8] = b(14 - i);
    }
    for i in 0..8 {
        mat[8 * n + (n - 8 + i)] = b(7 - i);
    }
}

fn line_run_penalty(len: usize, mut get: impl FnMut(usize) -> bool) -> u32 {
    let (mut score, mut run, mut prev) = (0u32, 1u32, get(0));
    for i in 1..len {
        let cur = get(i);
        if cur == prev {
            run += 1;
        } else {
            if run >= 5 {
                score += run - 2;
            }
            run = 1;
            prev = cur;
        }
    }
    if run >= 5 { score + (run - 2) } else { score }
}

fn penalty_score(mat: &[bool], n: usize) -> u32 {
    let mut score = 0u32;
    for i in 0..n {
        score += line_run_penalty(n, |x| mat[i * n + x]);
        score += line_run_penalty(n, |y| mat[y * n + i]);
    }
    for y in 0..(n - 1) {
        for x in 0..(n - 1) {
            let c = mat[y * n + x];
            if c == mat[y * n + x + 1] && c == mat[(y + 1) * n + x] && c == mat[(y + 1) * n + x + 1]
            {
                score += 3;
            }
        }
    }
    score
}

fn format_half_blocks(mat: &[bool], n: usize, quiet: usize) -> String {
    let total = n + quiet * 2;
    let light = |x: usize, y: usize| -> bool {
        if x < quiet || y < quiet || x >= quiet + n || y >= quiet + n {
            true
        } else {
            !mat[(y - quiet) * n + (x - quiet)]
        }
    };
    let mut out = String::with_capacity((total + 1) * total.div_ceil(2) * 3);
    let mut y = 0usize;
    while y < total {
        for x in 0..total {
            let top = light(x, y);
            let bot = if y + 1 < total { light(x, y + 1) } else { true };
            out.push(match (top, bot) {
                (true, true) => '█',
                (true, false) => '▀',
                (false, true) => '▄',
                (false, false) => ' ',
            });
        }
        out.push('\n');
        y += 2;
    }
    out
}
