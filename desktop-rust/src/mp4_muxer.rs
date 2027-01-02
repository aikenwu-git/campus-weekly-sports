//! Zero-dependency pure-Rust ISO BMFF (MP4) muxer for constant-framerate H.264 (avc1) streams.

use std::fs;
use std::path::Path;

fn mp4_box(box_type: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let total = (8 + payload.len()) as u32;
    let mut out = Vec::with_capacity(8 + payload.len());
    out.extend_from_slice(&total.to_be_bytes());
    out.extend_from_slice(box_type);
    out.extend_from_slice(payload);
    out
}

fn full_box(box_type: &[u8; 4], version: u8, flags: u32, payload: &[u8]) -> Vec<u8> {
    let vf = ((version as u32) << 24) | (flags & 0x00FF_FFFF);
    let mut body = Vec::with_capacity(4 + payload.len());
    body.extend_from_slice(&vf.to_be_bytes());
    body.extend_from_slice(payload);
    mp4_box(box_type, &body)
}

pub type H264Sample = (bool, Vec<u8>);
pub type ParsedH264Upload = (Vec<u8>, Vec<H264Sample>);

pub fn parse_h264_upload_blob(blob: &[u8]) -> Result<ParsedH264Upload, String> {
    if blob.len() < 12 || &blob[0..4] != b"H264" {
        return Err("Invalid H.264 upload payload header".into());
    }
    let mut off = 4usize;
    let avcc_len = u32::from_be_bytes(blob[off..off + 4].try_into().map_err(|_| "bad avcc len")?) as usize;
    off += 4;
    if off + avcc_len + 4 > blob.len() {
        return Err("Truncated avcC payload".into());
    }
    let avcc = blob[off..off + avcc_len].to_vec();
    off += avcc_len;
    let count = u32::from_be_bytes(blob[off..off + 4].try_into().map_err(|_| "bad count")?) as usize;
    off += 4;

    if off + count * 5 > blob.len() {
        return Err("Truncated sample table".into());
    }
    let mut meta = Vec::with_capacity(count);
    for _ in 0..count {
        let is_key = blob[off] != 0;
        let sz = u32::from_be_bytes(blob[off + 1..off + 5].try_into().map_err(|_| "bad sz")?) as usize;
        off += 5;
        meta.push((is_key, sz));
    }

    let mut samples = Vec::with_capacity(count);
    for (is_key, sz) in meta {
        if off + sz > blob.len() {
            return Err("Truncated H.264 sample payload".into());
        }
        samples.push((is_key, blob[off..off + sz].to_vec()));
        off += sz;
    }
    Ok((avcc, samples))
}

pub fn mux_h264_mp4(
    output_path: &Path,
    width: u16,
    height: u16,
    fps: u32,
    avcc_config: &[u8],
    samples: &[(bool, Vec<u8>)],
) -> Result<u64, String> {
    if samples.is_empty() {
        return Err("No encoded H.264 frames to mux".into());
    }
    if avcc_config.is_empty() {
        return Err("Missing H.264 avcC decoder configuration".into());
    }

    let timescale: u32 = fps * 1000;
    let sample_delta: u32 = 1000;
    let sample_count = samples.len() as u32;
    let duration_units: u32 = sample_count.saturating_mul(sample_delta);

    let mut ftyp_body = Vec::new();
    ftyp_body.extend_from_slice(b"isom");
    ftyp_body.extend_from_slice(&512u32.to_be_bytes());
    ftyp_body.extend_from_slice(b"isomiso2avc1mp41");
    let ftyp = mp4_box(b"ftyp", &ftyp_body);

    let mut mdat_payload = Vec::new();
    for (_, data) in samples {
        mdat_payload.extend_from_slice(data);
    }

    let build_moov = |mdat_data_offset: u32| -> Vec<u8> {
        let mut unity_matrix = Vec::with_capacity(36);
        for v in [0x0001_0000u32, 0, 0, 0, 0x0001_0000, 0, 0, 0, 0x4000_0000] {
            unity_matrix.extend_from_slice(&v.to_be_bytes());
        }

        let mut mvhd_p = Vec::new();
        mvhd_p.extend_from_slice(&0u32.to_be_bytes()); // creation
        mvhd_p.extend_from_slice(&0u32.to_be_bytes()); // modification
        mvhd_p.extend_from_slice(&timescale.to_be_bytes());
        mvhd_p.extend_from_slice(&duration_units.to_be_bytes());
        mvhd_p.extend_from_slice(&0x0001_0000u32.to_be_bytes()); // rate 1.0
        mvhd_p.extend_from_slice(&0x0100u16.to_be_bytes()); // volume
        mvhd_p.extend_from_slice(&[0u8; 10]);
        mvhd_p.extend_from_slice(&unity_matrix);
        mvhd_p.extend_from_slice(&[0u8; 24]);
        mvhd_p.extend_from_slice(&2u32.to_be_bytes()); // next track id
        let mvhd = full_box(b"mvhd", 0, 0, &mvhd_p);

        let mut tkhd_p = Vec::new();
        tkhd_p.extend_from_slice(&0u32.to_be_bytes());
        tkhd_p.extend_from_slice(&0u32.to_be_bytes());
        tkhd_p.extend_from_slice(&1u32.to_be_bytes()); // track_id
        tkhd_p.extend_from_slice(&0u32.to_be_bytes());
        tkhd_p.extend_from_slice(&duration_units.to_be_bytes());
        tkhd_p.extend_from_slice(&[0u8; 8]);
        tkhd_p.extend_from_slice(&0u16.to_be_bytes()); // layer
        tkhd_p.extend_from_slice(&0u16.to_be_bytes()); // alt group
        tkhd_p.extend_from_slice(&0u16.to_be_bytes()); // volume
        tkhd_p.extend_from_slice(&0u16.to_be_bytes());
        tkhd_p.extend_from_slice(&unity_matrix);
        tkhd_p.extend_from_slice(&((width as u32) << 16).to_be_bytes());
        tkhd_p.extend_from_slice(&((height as u32) << 16).to_be_bytes());
        let tkhd = full_box(b"tkhd", 0, 0x000003, &tkhd_p);

        let mut mdhd_p = Vec::new();
        mdhd_p.extend_from_slice(&0u32.to_be_bytes());
        mdhd_p.extend_from_slice(&0u32.to_be_bytes());
        mdhd_p.extend_from_slice(&timescale.to_be_bytes());
        mdhd_p.extend_from_slice(&duration_units.to_be_bytes());
        mdhd_p.extend_from_slice(&0x55C4u16.to_be_bytes()); // und
        mdhd_p.extend_from_slice(&0u16.to_be_bytes());
        let mdhd = full_box(b"mdhd", 0, 0, &mdhd_p);

        let mut hdlr_p = Vec::new();
        hdlr_p.extend_from_slice(&0u32.to_be_bytes());
        hdlr_p.extend_from_slice(b"vide");
        hdlr_p.extend_from_slice(&[0u8; 12]);
        hdlr_p.extend_from_slice(b"VideoHandler\0");
        let hdlr = full_box(b"hdlr", 0, 0, &hdlr_p);

        let vmhd = full_box(b"vmhd", 0, 1, &[0u8; 8]);
        let url_box = full_box(b"url ", 0, 1, &[]);
        let mut dref_p = Vec::new();
        dref_p.extend_from_slice(&1u32.to_be_bytes());
        dref_p.extend_from_slice(&url_box);
        let dinf = mp4_box(b"dinf", &full_box(b"dref", 0, 0, &dref_p));

        let avcc_box = mp4_box(b"avcC", avcc_config);
        let mut pasp_p = Vec::new();
        pasp_p.extend_from_slice(&1u32.to_be_bytes());
        pasp_p.extend_from_slice(&1u32.to_be_bytes());
        let pasp = mp4_box(b"pasp", &pasp_p);

        let mut avc1_p = Vec::new();
        avc1_p.extend_from_slice(&[0u8; 6]);
        avc1_p.extend_from_slice(&1u16.to_be_bytes()); // data_ref_idx
        avc1_p.extend_from_slice(&[0u8; 16]);
        avc1_p.extend_from_slice(&width.to_be_bytes());
        avc1_p.extend_from_slice(&height.to_be_bytes());
        avc1_p.extend_from_slice(&0x0048_0000u32.to_be_bytes());
        avc1_p.extend_from_slice(&0x0048_0000u32.to_be_bytes());
        avc1_p.extend_from_slice(&0u32.to_be_bytes());
        avc1_p.extend_from_slice(&1u16.to_be_bytes());
        avc1_p.extend_from_slice(&[0u8; 32]);
        avc1_p.extend_from_slice(&0x0018u16.to_be_bytes());
        avc1_p.extend_from_slice(&(-1i16).to_be_bytes());
        avc1_p.extend_from_slice(&avcc_box);
        avc1_p.extend_from_slice(&pasp);
        let avc1 = mp4_box(b"avc1", &avc1_p);

        let mut stsd_p = Vec::new();
        stsd_p.extend_from_slice(&1u32.to_be_bytes());
        stsd_p.extend_from_slice(&avc1);
        let stsd = full_box(b"stsd", 0, 0, &stsd_p);

        let mut stts_p = Vec::new();
        stts_p.extend_from_slice(&1u32.to_be_bytes());
        stts_p.extend_from_slice(&sample_count.to_be_bytes());
        stts_p.extend_from_slice(&sample_delta.to_be_bytes());
        let stts = full_box(b"stts", 0, 0, &stts_p);

        let key_indices: Vec<u32> = samples
            .iter()
            .enumerate()
            .filter_map(|(i, (is_key, _))| if *is_key { Some((i + 1) as u32) } else { None })
            .collect();
        let stss = if !key_indices.is_empty() {
            let mut stss_p = Vec::with_capacity(4 + key_indices.len() * 4);
            stss_p.extend_from_slice(&(key_indices.len() as u32).to_be_bytes());
            for idx in key_indices {
                stss_p.extend_from_slice(&idx.to_be_bytes());
            }
            full_box(b"stss", 0, 0, &stss_p)
        } else {
            Vec::new()
        };

        let mut stsc_p = Vec::new();
        stsc_p.extend_from_slice(&1u32.to_be_bytes());
        stsc_p.extend_from_slice(&1u32.to_be_bytes());
        stsc_p.extend_from_slice(&sample_count.to_be_bytes());
        stsc_p.extend_from_slice(&1u32.to_be_bytes());
        let stsc = full_box(b"stsc", 0, 0, &stsc_p);

        let mut stsz_p = Vec::with_capacity(8 + samples.len() * 4);
        stsz_p.extend_from_slice(&0u32.to_be_bytes());
        stsz_p.extend_from_slice(&sample_count.to_be_bytes());
        for (_, data) in samples {
            stsz_p.extend_from_slice(&(data.len() as u32).to_be_bytes());
        }
        let stsz = full_box(b"stsz", 0, 0, &stsz_p);

        let mut stco_p = Vec::new();
        stco_p.extend_from_slice(&1u32.to_be_bytes());
        stco_p.extend_from_slice(&mdat_data_offset.to_be_bytes());
        let stco = full_box(b"stco", 0, 0, &stco_p);

        let mut stbl_p = Vec::new();
        stbl_p.extend_from_slice(&stsd);
        stbl_p.extend_from_slice(&stts);
        stbl_p.extend_from_slice(&stss);
        stbl_p.extend_from_slice(&stsc);
        stbl_p.extend_from_slice(&stsz);
        stbl_p.extend_from_slice(&stco);
        let stbl = mp4_box(b"stbl", &stbl_p);

        let mut minf_p = Vec::new();
        minf_p.extend_from_slice(&vmhd);
        minf_p.extend_from_slice(&dinf);
        minf_p.extend_from_slice(&stbl);
        let minf = mp4_box(b"minf", &minf_p);

        let mut mdia_p = Vec::new();
        mdia_p.extend_from_slice(&mdhd);
        mdia_p.extend_from_slice(&hdlr);
        mdia_p.extend_from_slice(&minf);
        let mdia = mp4_box(b"mdia", &mdia_p);

        let mut trak_p = Vec::new();
        trak_p.extend_from_slice(&tkhd);
        trak_p.extend_from_slice(&mdia);
        let trak = mp4_box(b"trak", &trak_p);

        let mut moov_p = Vec::new();
        moov_p.extend_from_slice(&mvhd);
        moov_p.extend_from_slice(&trak);
        mp4_box(b"moov", &moov_p)
    };

    let moov_probe = build_moov(0);
    let mdat_data_offset = (ftyp.len() + moov_probe.len() + 8) as u32;
    let moov = build_moov(mdat_data_offset);
    let mdat = mp4_box(b"mdat", &mdat_payload);

    if let Some(parent) = output_path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let mut final_bytes = Vec::with_capacity(ftyp.len() + moov.len() + mdat.len());
    final_bytes.extend_from_slice(&ftyp);
    final_bytes.extend_from_slice(&moov);
    final_bytes.extend_from_slice(&mdat);
    fs::write(output_path, &final_bytes).map_err(|e| e.to_string())?;
    Ok(final_bytes.len() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_h264_upload_blob_roundtrip() {
        let avcc = vec![0x01, 0x64, 0x00, 0x28, 0xFF];
        let s1 = vec![0x00, 0x00, 0x00, 0x02, 0x65, 0x88];
        let mut blob = Vec::new();
        blob.extend_from_slice(b"H264");
        blob.extend_from_slice(&(avcc.len() as u32).to_be_bytes());
        blob.extend_from_slice(&avcc);
        blob.extend_from_slice(&1u32.to_be_bytes());
        blob.push(1);
        blob.extend_from_slice(&(s1.len() as u32).to_be_bytes());
        blob.extend_from_slice(&s1);

        let (parsed_avcc, samples) = parse_h264_upload_blob(&blob).expect("valid blob");
        assert_eq!(parsed_avcc, avcc);
        assert_eq!(samples.len(), 1);
        assert!(samples[0].0);
        assert_eq!(samples[0].1, s1);
    }
}
