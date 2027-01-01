"""Zero-dependency ISO-BMFF MP4 muxer for H.264 (AVC) video streams.

Produces fast-start (ftyp + moov + mdat) MP4 files with exact constant frame rate
(25 fps or 30 fps) compatible with Windows Media Player, Premiere Pro, JianYing,
DaVinci Resolve, VLC, and web browsers.
"""

from __future__ import annotations

import struct
from pathlib import Path
from typing import Iterable, List, Tuple


def _box(box_type: bytes, payload: bytes) -> bytes:
    size = 8 + len(payload)
    if size > 0xFFFFFFFF:
        return struct.pack(">I4sQ", 1, box_type, size + 8) + payload
    return struct.pack(">I4s", size, box_type) + payload


def _fullbox(box_type: bytes, version: int, flags: int, payload: bytes) -> bytes:
    header = struct.pack(">I", ((version & 0xFF) << 24) | (flags & 0xFFFFFF))
    return _box(box_type, header + payload)


def mux_h264_mp4(
    output_path: Path | str,
    width: int,
    height: int,
    fps: int,
    avcc_config: bytes,
    samples: Iterable[Tuple[bool, bytes]],
) -> dict:
    """Mux encoded H.264 (AVCC length-prefixed) samples into a fast-start MP4 file.

    Args:
        output_path: Destination `.mp4` path.
        width: Video width in pixels (e.g. 1920).
        height: Video height in pixels (e.g. 1080).
        fps: Exact integer frame rate (25 or 30).
        avcc_config: Raw AVCDecoderConfigurationRecord bytes from WebCodecs
            `meta.decoderConfig.description`.
        samples: Sequence of `(is_keyframe, sample_bytes)` tuples in decode/presentation order.

    Returns:
        Summary dict with frame_count, duration_sec, file_size, width, height, fps.
    """
    sample_list: List[Tuple[bool, bytes]] = list(samples)
    if not sample_list:
        raise ValueError("No video frames to mux")
    if not avcc_config:
        raise ValueError("Missing H.264 avcC decoder configuration")

    timescale = int(fps) * 1000
    sample_delta = 1000
    frame_count = len(sample_list)
    total_duration = frame_count * sample_delta

    sample_sizes = [len(data) for _, data in sample_list]
    keyframe_indices = [idx + 1 for idx, (is_key, _) in enumerate(sample_list) if is_key]
    if not keyframe_indices:
        keyframe_indices = [1]

    # ftyp box
    ftyp = _box(b"ftyp", b"isom" + struct.pack(">I", 0x200) + b"isomiso2avc1mp41")

    # Build moov twice so chunk offset (stco/co64) points cleanly to mdat payload
    # in fast-start order: [ftyp][moov][mdat].
    def _build_moov(mdat_data_offset: int, use_co64: bool) -> bytes:
        # mvhd (version 1 for 64-bit safety)
        unity_matrix = struct.pack(
            ">9I",
            0x00010000, 0, 0,
            0, 0x00010000, 0,
            0, 0, 0x40000000,
        )
        mvhd_payload = (
            struct.pack(">QQIQ", 0, 0, timescale, total_duration)
            + struct.pack(">IH", 0x00010000, 0x0100)
            + b"\x00" * 10
            + unity_matrix
            + b"\x00" * 24
            + struct.pack(">I", 2)  # next_track_ID
        )
        mvhd = _fullbox(b"mvhd", 1, 0, mvhd_payload)

        # tkhd (version 1, flags=3: track enabled + in movie)
        tkhd_payload = (
            struct.pack(">QQIIQ", 0, 0, 1, 0, total_duration)
            + b"\x00" * 8
            + struct.pack(">HHHH", 0, 0, 0, 0)
            + unity_matrix
            + struct.pack(">II", width << 16, height << 16)
        )
        tkhd = _fullbox(b"tkhd", 1, 0x000003, tkhd_payload)

        # mdhd (version 1)
        mdhd_payload = struct.pack(">QQIQHH", 0, 0, timescale, total_duration, 0x55C4, 0)
        mdhd = _fullbox(b"mdhd", 1, 0, mdhd_payload)

        # hdlr (vide)
        hdlr_payload = struct.pack(">I4s3I", 0, b"vide", 0, 0, 0) + b"VideoHandler\x00"
        hdlr = _fullbox(b"hdlr", 0, 0, hdlr_payload)

        # vmhd
        vmhd = _fullbox(b"vmhd", 0, 1, struct.pack(">HHHH", 0, 0, 0, 0))

        # dinf -> dref -> url
        url_box = _fullbox(b"url ", 0, 1, b"")
        dref = _fullbox(b"dref", 0, 0, struct.pack(">I", 1) + url_box)
        dinf = _box(b"dinf", dref)

        # stsd -> avc1 -> avcC + colr (BT.709 broadcast color profile)
        avcc_box = _box(b"avcC", avcc_config)
        colr_box = _box(b"colr", b"nclx" + struct.pack(">HHHB", 1, 1, 1, 0))
        compressor = b"\x00" * 32
        avc1_payload = (
            b"\x00" * 6
            + struct.pack(">H", 1)  # data_reference_index
            + struct.pack(">HHIII", 0, 0, 0, 0, 0)
            + struct.pack(">HHII", width, height, 0x00480000, 0x00480000)
            + struct.pack(">IH", 0, 1)
            + compressor
            + struct.pack(">Hh", 0x0018, -1)
            + avcc_box
            + colr_box
        )
        avc1 = _box(b"avc1", avc1_payload)
        stsd = _fullbox(b"stsd", 0, 0, struct.pack(">I", 1) + avc1)

        # stts (constant frame rate: 1 entry covers all frames!)
        stts = _fullbox(b"stts", 0, 0, struct.pack(">III", 1, frame_count, sample_delta))

        # stss (sync/keyframe indices)
        stss_entries = b"".join(struct.pack(">I", idx) for idx in keyframe_indices)
        stss = _fullbox(b"stss", 0, 0, struct.pack(">I", len(keyframe_indices)) + stss_entries)

        # stsc (all samples in 1 contiguous chunk)
        stsc = _fullbox(b"stsc", 0, 0, struct.pack(">IIII", 1, 1, frame_count, 1))

        # stsz (sample byte sizes)
        stsz_entries = b"".join(struct.pack(">I", sz) for sz in sample_sizes)
        stsz = _fullbox(b"stsz", 0, 0, struct.pack(">II", 0, frame_count) + stsz_entries)

        # stco / co64
        if use_co64:
            chunk_off_box = _fullbox(b"co64", 0, 0, struct.pack(">IQ", 1, mdat_data_offset))
        else:
            chunk_off_box = _fullbox(b"stco", 0, 0, struct.pack(">II", 1, mdat_data_offset))

        stbl = _box(b"stbl", stsd + stts + stss + stsc + stsz + chunk_off_box)
        minf = _box(b"minf", vmhd + dinf + stbl)
        mdia = _box(b"mdia", mdhd + hdlr + minf)
        trak = _box(b"trak", tkhd + mdia)
        return _box(b"moov", mvhd + trak)

    total_mdat_payload = sum(sample_sizes)
    mdat_header_size = 16 if (8 + total_mdat_payload) > 0xFFFFFFFF else 8

    # First pass to get exact moov length
    moov_probe = _build_moov(0, use_co64=False)
    mdat_data_offset = len(ftyp) + len(moov_probe) + mdat_header_size
    use_co64 = mdat_data_offset > 0xFFFFFFFF
    if use_co64:
        moov_probe = _build_moov(0, use_co64=True)
        mdat_data_offset = len(ftyp) + len(moov_probe) + mdat_header_size
    moov = _build_moov(mdat_data_offset, use_co64=use_co64)

    out_path = Path(output_path)
    out_path.parent.mkdir(parents=True, exist_ok=True)
    with out_path.open("wb") as f:
        f.write(ftyp)
        f.write(moov)
        if mdat_header_size == 16:
            f.write(struct.pack(">I4sQ", 1, b"mdat", 16 + total_mdat_payload))
        else:
            f.write(struct.pack(">I4s", 8 + total_mdat_payload, b"mdat"))
        for _, sample_bytes in sample_list:
            f.write(sample_bytes)

    file_size = out_path.stat().st_size
    return {
        "path": str(out_path),
        "filename": out_path.name,
        "width": width,
        "height": height,
        "fps": int(fps),
        "frame_count": frame_count,
        "duration_sec": round(frame_count / float(fps), 2),
        "file_size": file_size,
    }
