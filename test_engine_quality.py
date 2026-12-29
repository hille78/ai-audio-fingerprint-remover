"""
Regression tests for what the engine does to the sound.

They check that planted tones go away and that the music around them does not.
"""

import numpy as np
import pytest
import soundfile as sf

from ai_audio_fingerprint_remover import process_audio
from audio_processing_fixes import WatermarkRemovalFixes

SR = 44100
TONES = (16000, 19700)
LEVELS = ('gentle', 'moderate', 'aggressive', 'extreme')


def music(seconds, seed=1):
    """A bass and melody line with drum hits, in stereo, as (samples, 2)."""
    rng = np.random.default_rng(seed)
    n = int(seconds * SR)
    out = np.zeros(n)
    note = np.arange(int(SR * 0.9)) / SR
    for k in range(int(seconds * 2)):
        at = int(k * SR * 0.5)
        pitch = (220, 277, 330, 440, 392)[k % 5]
        voice = sum(np.sin(2 * np.pi * pitch * h * note) / h for h in range(1, 18))
        voice = (voice + 1.5 * np.sin(2 * np.pi * 82 * note)) * np.exp(-3 * note)
        voice[:3000] += 0.5 * rng.normal(size=3000) * np.exp(-np.arange(3000) / 500)
        out[at:at + len(voice)] += voice[:n - at]
    out = out / np.abs(out).max() * 0.6
    return np.stack([out, np.roll(out, 300)], axis=1)


def tones(n):
    t = np.arange(n) / SR
    gate = np.sin(2 * np.pi * 2 * t) > 0
    return 0.006 * np.sin(2 * np.pi * TONES[0] * t) + 0.01 * gate * np.sin(2 * np.pi * TONES[1] * t)


def band_db(audio, low, high):
    power = np.abs(np.fft.rfft(audio * np.hanning(len(audio)))) ** 2
    freqs = np.fft.rfftfreq(len(audio), 1 / SR)
    return 10 * np.log10(power[(freqs >= low) & (freqs < high)].sum() + 1e-20)


def rms_db(audio):
    return 20 * np.log10(np.sqrt(np.mean(audio ** 2)) + 1e-12)


def clean(tmp_path, audio, level='moderate', ext='wav', **options):
    source, target = tmp_path / f'in.{ext}', tmp_path / f'out.{ext}'
    sf.write(source, audio, SR, **options)
    _, stats = process_audio(str(source), str(target), level=level)
    before, _ = sf.read(source)
    after, rate = sf.read(target)
    assert rate == SR
    assert after.shape == before.shape
    assert np.isfinite(after).all()
    return before, after, stats


@pytest.mark.parametrize('level', LEVELS)
def test_removes_tones_and_keeps_the_music(tmp_path, level):
    pure = music(8)
    before, after, stats = clean(tmp_path, pure + tones(8 * SR)[:, None], level)
    assert stats.watermarks_detected == 2
    for channel in range(2):
        a, b = before[:, channel], after[:, channel]
        for tone in TONES:
            # The drums have energy here too, so compare with the same music
            # before a tone was ever added.
            left = band_db(b, tone - 60, tone + 60) - band_db(pure[:, channel], tone - 60, tone + 60)
            assert left < 6.5, f'{tone} Hz is still {left:.1f} dB above the music'
        for low, high in [(50, 200), (200, 450), (450, 1000), (1000, 4000), (4000, 12000)]:
            change = band_db(b, low, high) - band_db(a, low, high)
            assert abs(change) < 1.0, f'{low}-{high} Hz changed by {change:.1f} dB'
        assert abs(rms_db(b) - rms_db(a)) < 0.3


@pytest.mark.parametrize('ext', ['mp3', 'flac', 'aiff'])
def test_every_format(tmp_path, ext):
    audio = music(5) + tones(5 * SR)[:, None]
    before, after, stats = clean(tmp_path, audio, ext=ext)
    assert stats.watermarks_detected >= 1
    assert abs(rms_db(after) - rms_db(before)) < 0.3


@pytest.mark.parametrize('level', LEVELS)
def test_finds_nothing_in_plain_music(tmp_path, level):
    assert clean(tmp_path, music(8), level)[2].watermarks_detected == 0


def test_lossy_cutoff_is_not_a_tone(tmp_path):
    from scipy.signal import firwin, fftconvolve
    lowpass = firwin(1025, 16000, fs=SR)
    noisy = music(6) + np.random.default_rng(0).normal(scale=0.01, size=(6 * SR, 2))
    cut = np.stack([fftconvolve(c, lowpass, mode='same') for c in noisy.T], axis=1)
    assert clean(tmp_path, cut)[2].watermarks_detected == 0


def test_steady_noise_is_not_a_watermark(tmp_path):
    noise = np.random.default_rng(0).normal(scale=0.1, size=(6 * SR, 2))
    assert clean(tmp_path, noise)[2].watermarks_detected == 0


def test_finds_a_tone_that_cancels_in_mono(tmp_path):
    tone = tones(6 * SR)
    audio = music(6) + np.stack([tone, -tone], axis=1)
    before, after, stats = clean(tmp_path, audio)
    assert stats.watermarks_detected == 2
    change = band_db(after[:, 1], 15940, 16060) - band_db(before[:, 1], 15940, 16060)
    assert change < -18


def test_long_file_has_no_seams_and_keeps_its_ends(tmp_path):
    t = np.arange(95 * SR) / SR
    steady = 0.3 * np.sin(2 * np.pi * 300 * t) + 0.1 * np.sin(2 * np.pi * 450 * t)
    _, after, _ = clean(tmp_path, np.stack([steady, steady], axis=1), 'extreme')
    blocks = after[: 94 * 10 * (SR // 10), 0].reshape(-1, SR // 10)
    levels = np.array([rms_db(b) for b in blocks])
    assert np.ptp(levels) < 0.6, f'level wanders by {np.ptp(levels):.2f} dB'
    assert abs(rms_db(after[-SR // 10:, 0]) - np.median(levels)) < 0.6


def test_channels_drift_together(tmp_path):
    mono = music(8)[:, 0]
    _, after, _ = clean(tmp_path, np.stack([mono, mono], axis=1), 'extreme')
    side = rms_db(after[:, 0] - after[:, 1])
    assert side < rms_db(after[:, 0]) - 45


def test_keeps_bit_depth(tmp_path):
    clean(tmp_path, music(3), subtype='PCM_24')
    assert sf.info(tmp_path / 'out.wav').subtype == 'PCM_24'


@pytest.mark.parametrize('audio', [
    music(3)[:, 0],
    music(1)[:4410],
    music(1)[:300],
    np.zeros((SR, 2)),
    np.concatenate([np.zeros((SR, 2)), music(2)]),
    np.clip(music(3) * 4, -1, 1),
], ids=['mono', 'tenth of a second', '300 samples', 'silent', 'silent start', 'clipped'])
def test_unusual_input(tmp_path, audio):
    before, after, _ = clean(tmp_path, audio)
    if before.any():
        assert abs(rms_db(after) - rms_db(before)) < 1.0
    else:
        assert not after.any()


def test_limiter_only_touches_peaks():
    from ai_audio_fingerprint_remover import _limit
    quiet = np.full((2, SR), 0.5)
    quiet[0, SR // 2] = 1.3
    limited = _limit(quiet, 0.99)
    assert np.abs(limited).max() <= 0.99 + 1e-9
    assert np.array_equal(limited[:, :SR // 2 - 1000], quiet[:, :SR // 2 - 1000])
    # Both channels move together, which keeps the stereo image still.
    assert limited[1, SR // 2] < 0.5


def test_treble_survives_the_time_warp():
    from audio_processing_fixes import AudioQualityEnhancer
    t = np.arange(4 * SR) / SR
    tone = np.sin(2 * np.pi * 17000 * t).astype(np.float32)
    warped = AudioQualityEnhancer.smooth_time_warp(tone, SR, 0.002, np.random.default_rng(0))
    assert len(warped) == len(tone)
    assert abs(rms_db(warped) - rms_db(tone)) < 0.2


def test_held_low_note_is_left_alone():
    t = np.arange(4 * SR) / SR
    note = 0.5 * np.sin(2 * np.pi * 220 * t)
    assert WatermarkRemovalFixes.detect_suspicious_tones(note, SR) == []
