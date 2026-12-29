#!/usr/bin/env python3
"""
Comprehensive fixes for AI Audio Fingerprint Remover
Addresses silent outputs, noise artifacts, and audio corruption issues
"""

import numpy as np
import scipy.signal as signal
from scipy.ndimage import median_filter
import librosa
import logging
from typing import Tuple, Optional, List, Dict, Any

logger = logging.getLogger(__name__)


class AudioProcessingFixes:
    """Core fixes for audio processing issues."""
    
    @staticmethod
    def validate_audio_content(audio: np.ndarray, min_amplitude: float = 1e-10, 
                              context: str = "") -> bool:
        """
        Enhanced audio validation with detailed checking.
        
        Args:
            audio: Audio array to validate
            min_amplitude: Minimum amplitude threshold
            context: Description of where validation is happening
            
        Returns:
            True if audio is valid, False otherwise
        """
        if audio is None or len(audio) == 0:
            logger.warning(f"{context}: Audio is None or empty")
            return False
        
        # Check for NaN or inf values
        nan_count = np.sum(np.isnan(audio))
        inf_count = np.sum(np.isinf(audio))
        if nan_count > 0 or inf_count > 0:
            logger.warning(f"{context}: Found {nan_count} NaN and {inf_count} inf values")
            return False
        
        # Check maximum amplitude
        max_amp = np.max(np.abs(audio))
        if max_amp < min_amplitude:
            logger.warning(f"{context}: Max amplitude {max_amp:.2e} below threshold {min_amplitude:.2e}")
            return False
        
        # Check RMS (root mean square) - more robust than just max
        rms = np.sqrt(np.mean(audio**2))
        if rms < min_amplitude / 10:
            logger.warning(f"{context}: RMS {rms:.2e} too low")
            return False
        
        # Check for all zeros
        non_zero_count = np.count_nonzero(audio)
        if non_zero_count == 0:
            logger.warning(f"{context}: Audio is all zeros")
            return False
        
        # Check if audio has reasonable dynamic range
        if max_amp > 0:
            dynamic_range = 20 * np.log10(max_amp / (rms + 1e-10))
            if dynamic_range > 100:  # Suspiciously high dynamic range
                logger.warning(f"{context}: Suspicious dynamic range: {dynamic_range:.1f} dB")
        
        return True
    
    @staticmethod
    def safe_filter_design(sr: int, freq_range: List[float], audio_length: int,
                          base_filter_order: int = 4) -> Tuple[Optional[np.ndarray], Optional[np.ndarray]]:
        """
        Safely design a bandstop filter with comprehensive validation.
        
        Args:
            sr: Sample rate
            freq_range: [low_freq, high_freq] to filter
            audio_length: Length of audio to be filtered
            base_filter_order: Base filter order
            
        Returns:
            (b, a) filter coefficients or (None, None) if design fails
        """
        nyquist = sr / 2
        low_freq, high_freq = freq_range
        
        # Validate frequency range
        if low_freq <= 0 or high_freq >= nyquist:
            logger.warning(f"Invalid frequency range: {freq_range} (Nyquist: {nyquist})")
            return None, None
        
        if low_freq >= high_freq:
            logger.warning(f"Invalid frequency range: low >= high ({low_freq} >= {high_freq})")
            return None, None
        
        # Adaptive filter order based on audio length
        min_length_per_order = 50  # Need at least 50 samples per filter order
        max_possible_order = max(1, audio_length // min_length_per_order)
        filter_order = min(base_filter_order, max_possible_order)
        
        if filter_order < 2:
            logger.warning(f"Audio too short for filtering: {audio_length} samples")
            return None, None
        
        # Normalize frequencies
        low_norm = low_freq / nyquist
        high_norm = high_freq / nyquist
        
        # Add safety margins to prevent numerical issues
        low_norm = max(0.01, low_norm)  # At least 1% of Nyquist
        high_norm = min(0.99, high_norm)  # At most 99% of Nyquist
        
        # Ensure reasonable filter bandwidth
        bandwidth = high_norm - low_norm
        if bandwidth < 0.01:  # Less than 1% bandwidth
            logger.warning(f"Filter bandwidth too narrow: {bandwidth:.3f}")
            return None, None
        
        try:
            # Design filter with error handling
            b, a = signal.butter(filter_order, [low_norm, high_norm], btype='bandstop')
            
            # Check filter stability
            poles = np.roots(a)
            if np.any(np.abs(poles) >= 1.0):
                logger.warning(f"Unstable filter detected (poles outside unit circle)")
                # Try lower order
                if filter_order > 2:
                    return AudioProcessingFixes.safe_filter_design(
                        sr, freq_range, audio_length, filter_order - 1
                    )
                return None, None
            
            # Check for numerical issues
            if np.any(np.isnan(b)) or np.any(np.isnan(a)) or np.any(np.isinf(b)) or np.any(np.isinf(a)):
                logger.warning("Filter coefficients contain NaN or inf")
                return None, None
            
            return b, a
            
        except Exception as e:
            logger.warning(f"Filter design failed: {e}")
            return None, None
    
    @staticmethod
    def safe_filter_apply(audio: np.ndarray, b: np.ndarray, a: np.ndarray,
                         blend_factor: float = 0.7) -> Optional[np.ndarray]:
        """
        Safely apply a filter with validation and blending.
        
        Args:
            audio: Input audio
            b, a: Filter coefficients
            blend_factor: How much of filtered signal to blend (0-1)
            
        Returns:
            Filtered audio or None if filtering fails
        """
        try:
            # Use filtfilt for zero-phase filtering
            filtered = signal.filtfilt(b, a, audio)
            
            # Validate filtered output
            if not AudioProcessingFixes.validate_audio_content(filtered, context="Post-filter"):
                logger.warning("Filtered audio failed validation")
                return None
            
            # Check if filter removed too much content
            original_rms = np.sqrt(np.mean(audio**2))
            filtered_rms = np.sqrt(np.mean(filtered**2))
            
            if original_rms > 0 and filtered_rms / original_rms < 0.1:
                logger.warning(f"Filter removed too much content: {filtered_rms/original_rms:.1%} remaining")
                return None
            
            # Blend with original to preserve quality
            result = (1 - blend_factor) * audio + blend_factor * filtered
            
            return result
            
        except Exception as e:
            logger.warning(f"Filter application failed: {e}")
            return None
    
    @staticmethod
    def safe_nan_cleanup(audio: np.ndarray, fallback: Optional[np.ndarray] = None) -> np.ndarray:
        """
        Safely clean NaN/inf values using interpolation instead of zeroing.
        
        Args:
            audio: Audio with potential NaN/inf values
            fallback: Fallback audio if cleanup fails
            
        Returns:
            Cleaned audio
        """
        # Check if cleanup is needed
        if not (np.any(np.isnan(audio)) or np.any(np.isinf(audio))):
            return audio
        
        result = audio.copy()
        
        # Find valid samples
        valid_mask = np.isfinite(audio)
        valid_ratio = np.sum(valid_mask) / len(audio)
        
        if valid_ratio < 0.5:
            logger.warning(f"Too many invalid samples: {1-valid_ratio:.1%}")
            return fallback if fallback is not None else np.zeros_like(audio)
        
        if valid_ratio < 1.0:
            # Interpolate invalid samples
            valid_indices = np.where(valid_mask)[0]
            invalid_indices = np.where(~valid_mask)[0]
            
            if len(valid_indices) > 1:
                # Linear interpolation for invalid samples
                result[invalid_indices] = np.interp(
                    invalid_indices, valid_indices, audio[valid_indices]
                )
            else:
                # Not enough valid samples for interpolation
                result[~valid_mask] = 0.0
        
        return result
    
    @staticmethod
    def adaptive_processing_strength(audio: np.ndarray, sr: int, 
                                   base_strength: float) -> float:
        """
        Adaptively adjust processing strength based on audio characteristics.
        
        Args:
            audio: Input audio
            sr: Sample rate
            base_strength: Base processing strength (0-1)
            
        Returns:
            Adjusted strength
        """
        # Analyze audio characteristics
        rms = np.sqrt(np.mean(audio**2))
        
        # Check spectral centroid (brightness)
        stft = np.abs(librosa.stft(audio, n_fft=2048))
        freqs = librosa.fft_frequencies(sr=sr, n_fft=2048)
        spectral_centroid = np.sum(freqs[:, np.newaxis] * stft, axis=0) / (np.sum(stft, axis=0) + 1e-10)
        avg_centroid = np.mean(spectral_centroid)
        
        # Reduce strength for quiet or dark audio
        if rms < 0.01:  # Very quiet
            strength_multiplier = 0.5
        elif avg_centroid < sr * 0.1:  # Dark/muffled audio
            strength_multiplier = 0.7
        else:
            strength_multiplier = 1.0
        
        return base_strength * strength_multiplier
    
    @staticmethod
    def safe_time_stretch(audio: np.ndarray, rate: float) -> np.ndarray:
        """
        Safely apply time stretching with fallback.
        
        Args:
            audio: Input audio
            rate: Stretch rate
            
        Returns:
            Stretched audio
        """
        try:
            # Limit stretch rate to reasonable bounds
            rate = np.clip(rate, 0.5, 2.0)
            
            # Apply time stretch
            stretched = librosa.effects.time_stretch(audio, rate=rate)
            
            # Validate result
            if AudioProcessingFixes.validate_audio_content(stretched, context="Time stretch"):
                return stretched
            else:
                logger.warning("Time stretch failed validation, returning original")
                return audio
                
        except Exception as e:
            logger.warning(f"Time stretch failed: {e}")
            return audio
    
    @staticmethod
    def safe_stft_processing(audio: np.ndarray, sr: int, 
                            process_func, n_fft: int = 2048) -> np.ndarray:
        """
        Safely process audio in STFT domain with validation.
        
        Args:
            audio: Input audio
            sr: Sample rate
            process_func: Function to process STFT
            n_fft: FFT size
            
        Returns:
            Processed audio
        """
        try:
            # Ensure audio length is sufficient for STFT
            if len(audio) < n_fft:
                logger.warning(f"Audio too short for STFT: {len(audio)} < {n_fft}")
                return audio
            
            # Compute STFT
            hop_length = n_fft // 4
            stft = librosa.stft(audio, n_fft=n_fft, hop_length=hop_length)
            
            # Process STFT
            processed_stft = process_func(stft, sr)
            
            # Validate STFT
            if np.any(np.isnan(processed_stft)) or np.any(np.isinf(processed_stft)):
                logger.warning("Processed STFT contains NaN/inf")
                return audio
            
            # Convert back to time domain
            result = librosa.istft(processed_stft, hop_length=hop_length)
            
            # Ensure same length as input
            if len(result) != len(audio):
                if len(result) > len(audio):
                    result = result[:len(audio)]
                else:
                    result = np.pad(result, (0, len(audio) - len(result)))
            
            # Validate result
            if AudioProcessingFixes.validate_audio_content(result, context="STFT processing"):
                return result
            else:
                logger.warning("STFT processing failed validation")
                return audio
                
        except Exception as e:
            logger.warning(f"STFT processing failed: {e}")
            return audio


class WatermarkRemovalFixes:
    """Finds and removes narrow tones and raised bands, and nothing else.

    A bin only counts as suspicious when it stands above the spectrum on *both*
    sides of it. Loud music, drum hits and the cutoff edge of lossy formats do
    not, so they pass through untouched.
    """

    # Steady tones below this are far more likely to be music.
    MIN_TONE_FREQ = 4000.0
    # Up to here a tone must be nearly constant to count, because held notes
    # still have strong harmonics.
    MUSIC_LIMIT = 10000.0
    _GAP = 3    # Bins skipped on each side of a tone (its main lobe).
    _SIDE = 9   # Bins per side used to estimate the surrounding level.

    @classmethod
    def _surroundings(cls, magnitude: np.ndarray) -> np.ndarray:
        """Per-frame level around each bin: the louder of its two sides."""
        median = median_filter(magnitude, size=(cls._SIDE, 1), mode='nearest')
        shift = cls._GAP + cls._SIDE // 2
        padded = np.pad(median, ((shift, shift), (0, 0)), mode='edge')
        return np.maximum(padded[:-2 * shift], padded[2 * shift:])

    @staticmethod
    def find_persistent_tones(audio: np.ndarray, sr: int,
                              min_prominence_db: float = 12.0,
                              n_fft: int = 4096,
                              max_tones: int = 32) -> List[Dict[str, Any]]:
        """
        Find tones that hold one frequency through much of the audio.

        Returns:
            List of dicts with 'freq_range', 'prominence_db' and 'persistence',
            most prominent first.
        """
        cls = WatermarkRemovalFixes
        while n_fft > len(audio) // 4 and n_fft > 512:
            n_fft //= 2
        if len(audio) < n_fft:
            return []

        # About 1500 frames are plenty to judge persistence in a long file.
        hop_length = max(n_fft // 4, len(audio) // 1500)
        freqs = librosa.fft_frequencies(sr=sr, n_fft=n_fft)
        bin_width = freqs[1]
        first = int(cls.MIN_TONE_FREQ / bin_width)
        margin = cls._GAP + cls._SIDE
        if first + margin >= len(freqs):
            return []
        # center=False keeps padding from smearing tones at the ends.
        stft = librosa.stft(audio, n_fft=n_fft, hop_length=hop_length, center=False)
        magnitude = np.abs(stft)
        peak = magnitude.max()
        if peak <= 0:
            return []
        # Frames that are silent say nothing about persistence.
        sounding = magnitude.max(axis=0) > peak * 1e-4
        magnitude = magnitude[max(first - margin, 0):, sounding]
        freqs = freqs[max(first - margin, 0):]

        floor = np.maximum(cls._surroundings(magnitude), peak * 1e-6)
        ratio = magnitude / floor
        persistence = (ratio > 10 ** (min_prominence_db / 20)).mean(axis=1)
        needed = np.where(freqs < cls.MUSIC_LIMIT, 0.9, 0.4)
        hits = (persistence >= needed) & (freqs >= cls.MIN_TONE_FREQ)

        tones = []
        edges = np.flatnonzero(np.diff(np.concatenate(([0], hits.astype(int), [0]))))
        for low, high in zip(edges[::2], edges[1::2]):
            loud = ratio[low:high].max(axis=0)
            loud = loud[loud > 10 ** (min_prominence_db / 20)]
            tones.append({
                'freq_range': [
                    float(max(freqs[low] - bin_width, 0.0)),
                    float(min(freqs[high - 1] + bin_width, sr / 2)),
                ],
                'prominence_db': float(20 * np.log10(np.median(loud))),
                'persistence': float(persistence[low:high].max()),
            })
        tones.sort(key=lambda tone: tone['prominence_db'], reverse=True)
        return tones[:max_tones]

    @staticmethod
    def band_excess_db(audio: np.ndarray, sr: int, freq_range: List[float]) -> float:
        """How far a band's typical level stands above both of its neighbours."""
        low, high = freq_range
        width = max(high - low, 500.0)
        if len(audio) < 512 or high + width / 2 > sr / 2:
            return 0.0
        freqs, power = signal.welch(audio, sr, nperseg=min(4096, len(audio)))

        def level(a, b):
            bins = power[(freqs >= a) & (freqs < b)]
            return 10 * np.log10(np.median(bins) + 1e-20) if len(bins) else np.inf

        return float(level(low, high) - max(level(low - width, low), level(high, high + width)))

    @staticmethod
    def conservative_frequency_removal(audio: np.ndarray, sr: int,
                                     freq_ranges: List[Tuple[float, float]],
                                     max_attenuation_db: float = 20) -> np.ndarray:
        """
        Pull the given bands down to the level of the spectrum around them.

        Bands that do not stand out are left alone, so a wrong guess about a
        band does no harm.

        Args:
            audio: Input audio
            sr: Sample rate
            freq_ranges: List of (low_freq, high_freq) to attenuate
            max_attenuation_db: Maximum attenuation in dB

        Returns:
            Processed audio
        """
        cls = WatermarkRemovalFixes
        ranges = [(low, high) for low, high in freq_ranges if low < high and low < sr / 2]
        n_fft = 4096
        while n_fft > len(audio) // 4 and n_fft > 512:
            n_fft //= 2
        if not ranges or len(audio) < n_fft:
            return audio.copy()

        least_gain = 10 ** (-max_attenuation_db / 20)

        def process_stft(stft, sample_rate):
            magnitude = np.abs(stft)
            bin_width = sample_rate / n_fft
            gains = np.ones(magnitude.shape, dtype=magnitude.dtype)
            for low, high in ranges:
                first = max(int(np.floor(low / bin_width)), 1)
                last = min(int(np.ceil(high / bin_width)) + 1, magnitude.shape[0])
                below = magnitude[max(first - cls._SIDE, 0):first]
                above = magnitude[last:last + cls._SIDE]
                sides = [np.median(side, axis=0) for side in (below, above) if len(side)]
                target = np.max(sides, axis=0)
                band = magnitude[first:last]
                if last - first <= 2 * cls._GAP + 6:
                    # A tone: flatten each bin.
                    level = band
                else:
                    # A wide band: move it as a whole to keep its texture, and
                    # only when it clearly stands out.
                    level = np.median(band, axis=0, keepdims=True)
                    level = np.where(level > target * 1.4, level, 0)
                gain = np.clip(target / np.maximum(level, 1e-12), least_gain, 1.0)
                gains[first:last] = np.minimum(gains[first:last], gain)
            return stft * gains

        return AudioProcessingFixes.safe_stft_processing(audio, sr, process_stft, n_fft=n_fft)

    @staticmethod
    def psychoacoustic_watermark_removal(audio: np.ndarray, sr: int,
                                       watermark_freqs: List[float]) -> np.ndarray:
        """
        Remove watermarks using psychoacoustic masking principles.
        
        Args:
            audio: Input audio
            sr: Sample rate
            watermark_freqs: List of watermark frequencies
            
        Returns:
            Processed audio
        """
        def process_stft(stft, sr):
            magnitude = np.abs(stft)
            phase = np.angle(stft)
            
            # Calculate masking threshold
            # Simple approximation: 20dB below local average
            kernel_size = 5
            local_avg = signal.convolve2d(
                magnitude, 
                np.ones((kernel_size, 1)) / kernel_size,
                mode='same',
                boundary='wrap'
            )
            masking_threshold = local_avg * 0.1  # -20dB
            
            # Attenuate watermark frequencies only where they exceed masking
            freqs = librosa.fft_frequencies(sr=sr, n_fft=(stft.shape[0] - 1) * 2)
            
            for wm_freq in watermark_freqs:
                if 0 < wm_freq < sr / 2:
                    # Find closest frequency bin
                    freq_bin = np.argmin(np.abs(freqs - wm_freq))
                    
                    # Only attenuate if above masking threshold
                    mask = magnitude[freq_bin, :] > masking_threshold[freq_bin, :]
                    magnitude[freq_bin, mask] *= 0.1  # -20dB attenuation
            
            # Reconstruct STFT
            return magnitude * np.exp(1j * phase)
        
        return AudioProcessingFixes.safe_stft_processing(audio, sr, process_stft)

    @staticmethod
    def suppress_repeating_watermark_peaks(
        audio: np.ndarray,
        sr: int,
        max_peaks: int = 12,
        attenuation_db: float = 30.0,
        min_prominence_db: float = 12.0,
    ) -> np.ndarray:
        """Find persistent tones and pull them down to the level around them.

        Args:
            audio: Input audio signal.
            sr: Sample rate.
            max_peaks: Maximum number of tones to attenuate.
            attenuation_db: Most attenuation applied to a tone.
            min_prominence_db: How far a tone must stand out to be touched.
        """
        tones = WatermarkRemovalFixes.find_persistent_tones(
            audio, sr, min_prominence_db, max_tones=max_peaks
        )
        return WatermarkRemovalFixes.conservative_frequency_removal(
            audio, sr, [tone['freq_range'] for tone in tones], attenuation_db
        )

    @staticmethod
    def detect_suspicious_tones(
        audio: np.ndarray,
        sr: int,
        n_fft: int = 2048,
        max_candidates: int = 8,
        min_prominence_db: float = 12.0,
    ) -> List[Tuple[float, float]]:
        """Return (low_freq, high_freq) for each persistent tone."""
        tones = WatermarkRemovalFixes.find_persistent_tones(
            audio, sr, min_prominence_db, n_fft, max_candidates
        )
        return [tuple(tone['freq_range']) for tone in tones]


class AudioQualityEnhancer:
    """Post-processing to enhance audio quality after watermark removal."""
    
    @staticmethod
    def smooth_time_warp(audio: np.ndarray, sr: int, amount: float,
                         rng: np.random.Generator) -> np.ndarray:
        """
        Let the tempo drift slightly, like a tape machine.

        The start, the end and the length stay where they are. Give both
        channels of a stereo file a generator with the same seed, or the stereo
        image will wander.

        Args:
            audio: Mono audio
            sr: Sample rate
            amount: Largest change in speed, as a fraction
            rng: Source of the drift
        """
        n = len(audio)
        if amount <= 0 or n < sr:
            return audio
        # A new random speed twice a second, joined by straight lines.
        knots = np.linspace(0, n - 1, max(4, int(n / sr * 2)))
        speed = np.clip(rng.normal(scale=amount / 3, size=len(knots)), -amount, amount)
        step = knots[1] - knots[0]
        drift = np.concatenate(([0.0], np.cumsum((speed[1:] + speed[:-1]) / 2 * step)))
        drift -= np.linspace(0, drift[-1], len(drift))

        # Read between samples with a windowed sinc, which keeps the treble.
        half, phases = 16, 4096
        taps = np.arange(-half + 1, half + 1)
        offsets = taps[None, :] - np.arange(phases + 1)[:, None] / phases
        kernel = np.sinc(offsets) * np.cos(np.pi * offsets / (2 * half + 2)) ** 2
        kernel = (kernel / kernel.sum(axis=1, keepdims=True)).astype(np.float32)
        padded = np.pad(audio, half)
        windows = np.lib.stride_tricks.sliding_window_view(padded, 2 * half)

        result = np.empty(n, dtype=audio.dtype)
        for start in range(0, n, 1 << 17):
            at = np.arange(start, min(start + (1 << 17), n), dtype=np.float64)
            at = np.clip(at + np.interp(at, knots, drift), 0, n - 1)
            whole = at.astype(np.int64)
            phase = np.rint((at - whole) * phases).astype(np.int64)
            # Tap 0 (offset -half + 1) of sample `whole` is padded[whole + 1].
            block = np.einsum('ij,ij->i', windows[whole + 1], kernel[phase])
            result[start:start + len(at)] = block
        return result

    @staticmethod
    def add_natural_variations(audio: np.ndarray, sr: int,
                             variation_amount: float = 0.001,
                             rng: Optional[np.random.Generator] = None) -> np.ndarray:
        """
        Add subtle natural variations in timing, level and noise floor.

        Args:
            audio: Input audio
            sr: Sample rate
            variation_amount: Amount of variation (0-1)
            rng: Random source; pass equally seeded ones for stereo channels

        Returns:
            Enhanced audio
        """
        rng = rng or np.random.default_rng()
        result = AudioQualityEnhancer.smooth_time_warp(audio, sr, variation_amount, rng)

        # A slowly varying level.
        points = max(8, int(len(audio) / sr * 2))
        level = rng.normal(scale=variation_amount, size=points)
        positions = np.linspace(0, len(audio), points)
        result = result * (1.0 + np.interp(np.arange(len(audio)), positions, level))

        # Noise under the quiet parts, 40 dB below what is already there, so
        # that silence stays silent.
        frame_length, hop_length = 2048, 512
        if len(audio) >= frame_length:
            rms = librosa.feature.rms(y=result, frame_length=frame_length,
                                      hop_length=hop_length)[0]
            quiet = rms <= np.percentile(rms, 10)
            noise_level = np.where(quiet, np.minimum(rms * 0.01, variation_amount * 0.1), 0)
            noise_level = np.interp(np.arange(len(result)),
                                    np.arange(len(rms)) * hop_length, noise_level)
            result = result + rng.normal(size=len(result)) * noise_level

        return result.astype(audio.dtype)

    @staticmethod
    def harmonic_enhancement(audio: np.ndarray, sr: int,
                           enhancement_amount: float = 0.05) -> np.ndarray:
        """
        Blend in a little soft saturation.

        Args:
            audio: Input audio
            sr: Sample rate
            enhancement_amount: Share of the saturated signal (0-1)
        """
        return audio + enhancement_amount * (np.tanh(audio) - audio)


# Example usage and testing
if __name__ == "__main__":
    # Test the fixes
    import soundfile as sf
    
    # Create test signal
    duration = 1.0
    sr = 44100
    t = np.linspace(0, duration, int(sr * duration))
    
    # Complex test signal with multiple components
    test_audio = (
        0.3 * np.sin(2 * np.pi * 440 * t) +  # A4
        0.2 * np.sin(2 * np.pi * 880 * t) +  # A5
        0.1 * np.sin(2 * np.pi * 1320 * t) + # E6
        0.05 * np.random.randn(len(t))       # Noise
    )
    
    # Add some problematic values
    test_audio[1000:1010] = np.nan
    test_audio[2000:2010] = np.inf
    
    print("Testing audio processing fixes...")
    
    # Test validation
    print(f"1. Validation test: {AudioProcessingFixes.validate_audio_content(test_audio)}")
    
    # Test NaN cleanup
    cleaned = AudioProcessingFixes.safe_nan_cleanup(test_audio)
    print(f"2. NaN cleanup test: {AudioProcessingFixes.validate_audio_content(cleaned)}")
    
    # Test filter design
    b, a = AudioProcessingFixes.safe_filter_design(sr, [18000, 20000], len(cleaned))
    print(f"3. Filter design test: {'Success' if b is not None else 'Failed'}")
    
    # Test conservative watermark removal
    watermark_cleaned = WatermarkRemovalFixes.conservative_frequency_removal(
        cleaned, sr, [(19000, 20000), (15000, 16000)]
    )
    print(f"4. Watermark removal test: {AudioProcessingFixes.validate_audio_content(watermark_cleaned)}")
    
    # Test quality enhancement
    enhanced = AudioQualityEnhancer.add_natural_variations(watermark_cleaned, sr)
    print(f"5. Quality enhancement test: {AudioProcessingFixes.validate_audio_content(enhanced)}")
    
    # Save test output
    sf.write("test_fixes_comprehensive.wav", enhanced, sr)
    print("\nTest complete! Output saved to test_fixes_comprehensive.wav")