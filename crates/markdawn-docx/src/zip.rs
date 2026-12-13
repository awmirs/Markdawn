use markdawn_raster::png_enc::crc32;
use miniz_oxide::deflate::compress_to_vec;

/// Builds a standard OOXML-compliant ZIP archive using raw Deflate (method 8),
/// falling back to Store (method 0) when compressed output is not smaller.
pub fn build_docx_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = Vec::with_capacity(entries.iter().map(|(_, d)| d.len()).sum::<usize>() + 2048);
    let mut central = Vec::with_capacity(entries.len() * 96);

    for &(name, data) in entries {
        let local_offset = out.len() as u32;
        let name_bytes = name.as_bytes();
        let sum = crc32(data);
        let uncomp_size = data.len() as u32;

        let deflated = if data.is_empty() {
            Vec::new()
        } else {
            compress_to_vec(data, 6)
        };
        let (method, payload): (u16, &[u8]) = if !data.is_empty() && deflated.len() < data.len() {
            (8, &deflated)
        } else {
            (0, data)
        };
        let comp_size = payload.len() as u32;

        // Local file header
        out.extend_from_slice(&0x0403_4B50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes()); // version needed (2.0)
        out.extend_from_slice(&0x0800u16.to_le_bytes()); // UTF-8 filename flag
        out.extend_from_slice(&method.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // mod time
        out.extend_from_slice(&0x0021u16.to_le_bytes()); // DOS date 1980-01-01
        out.extend_from_slice(&sum.to_le_bytes());
        out.extend_from_slice(&comp_size.to_le_bytes());
        out.extend_from_slice(&uncomp_size.to_le_bytes());
        out.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // extra field len
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(payload);

        // Central directory header
        central.extend_from_slice(&0x0201_4B50u32.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes()); // version made by
        central.extend_from_slice(&20u16.to_le_bytes()); // version needed
        central.extend_from_slice(&0x0800u16.to_le_bytes()); // UTF-8 flag
        central.extend_from_slice(&method.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0x0021u16.to_le_bytes());
        central.extend_from_slice(&sum.to_le_bytes());
        central.extend_from_slice(&comp_size.to_le_bytes());
        central.extend_from_slice(&uncomp_size.to_le_bytes());
        central.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u32.to_le_bytes());
        central.extend_from_slice(&local_offset.to_le_bytes());
        central.extend_from_slice(name_bytes);
    }

    let cd_offset = out.len() as u32;
    let cd_size = central.len() as u32;
    out.extend_from_slice(&central);

    let count = entries.len() as u16;
    out.extend_from_slice(&0x0605_4B50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

#[cfg(test)]
pub(crate) fn read_zip_entries(
    bytes: &[u8],
) -> Result<std::collections::BTreeMap<String, Vec<u8>>, String> {
    use miniz_oxide::inflate::decompress_to_vec;
    use std::collections::BTreeMap;

    let mut eocd = None;
    let min_pos = bytes.len().saturating_sub(65_557);
    let mut i = bytes.len().saturating_sub(22);
    loop {
        if bytes.get(i..i + 4) == Some(&0x0605_4B50u32.to_le_bytes()) {
            eocd = Some(i);
            break;
        }
        if i <= min_pos || i == 0 {
            break;
        }
        i -= 1;
    }
    let eocd_off = eocd.ok_or_else(|| "Missing ZIP EOCD".to_string())?;
    let total_entries = u16::from_le_bytes([bytes[eocd_off + 10], bytes[eocd_off + 11]]) as usize;
    let cd_off = u32::from_le_bytes([
        bytes[eocd_off + 16],
        bytes[eocd_off + 17],
        bytes[eocd_off + 18],
        bytes[eocd_off + 19],
    ]) as usize;

    let mut out = BTreeMap::new();
    let mut cur = cd_off;
    for _ in 0..total_entries {
        if bytes.get(cur..cur + 4) != Some(&0x0201_4B50u32.to_le_bytes()) {
            return Err("Invalid central directory signature".into());
        }
        let method = u16::from_le_bytes([bytes[cur + 10], bytes[cur + 11]]);
        let expected_crc =
            u32::from_le_bytes([bytes[cur + 16], bytes[cur + 17], bytes[cur + 18], bytes[cur + 19]]);
        let comp_sz = u32::from_le_bytes([
            bytes[cur + 20],
            bytes[cur + 21],
            bytes[cur + 22],
            bytes[cur + 23],
        ]) as usize;
        let uncomp_sz = u32::from_le_bytes([
            bytes[cur + 24],
            bytes[cur + 25],
            bytes[cur + 26],
            bytes[cur + 27],
        ]) as usize;
        let name_len = u16::from_le_bytes([bytes[cur + 28], bytes[cur + 29]]) as usize;
        let extra_len = u16::from_le_bytes([bytes[cur + 30], bytes[cur + 31]]) as usize;
        let comment_len = u16::from_le_bytes([bytes[cur + 32], bytes[cur + 33]]) as usize;
        let local_off = u32::from_le_bytes([
            bytes[cur + 42],
            bytes[cur + 43],
            bytes[cur + 44],
            bytes[cur + 45],
        ]) as usize;
        let name = std::str::from_utf8(&bytes[cur + 46..cur + 46 + name_len])
            .map_err(|e| format!("Invalid UTF-8 ZIP filename: {e}"))?
            .to_string();
        cur += 46 + name_len + extra_len + comment_len;

        if bytes.get(local_off..local_off + 4) != Some(&0x0403_4B50u32.to_le_bytes()) {
            return Err(format!("Invalid local header for {name}"));
        }
        let l_name = u16::from_le_bytes([bytes[local_off + 26], bytes[local_off + 27]]) as usize;
        let l_extra = u16::from_le_bytes([bytes[local_off + 28], bytes[local_off + 29]]) as usize;
        let data_start = local_off + 30 + l_name + l_extra;
        let compressed = &bytes[data_start..data_start + comp_sz];
        let data = match method {
            0 => compressed.to_vec(),
            8 => decompress_to_vec(compressed)
                .map_err(|e| format!("Deflate error on {name}: {e:?}"))?,
            other => return Err(format!("Unsupported compression method {other} for {name}")),
        };
        if data.len() != uncomp_sz {
            return Err(format!("Size mismatch for {name}"));
        }
        if crc32(&data) != expected_crc {
            return Err(format!("CRC32 mismatch for {name}"));
        }
        out.insert(name, data);
    }
    Ok(out)
}
