# dsp

Spectra of sound: how loud each frequency is in some samples. It has a fast Fourier transform, the window of
Hann, and bands for a visualizer. It is plain Krait without effects, and works in `krait run --interp` too.

```sh
krait install dsp
```

```krait
// Two tones at once, shown as bars of a spectrum.
mod std;
mod dsp;
use std::vec::Vec;

fn main() {
    let rate = 44100;
    let mut samples: Vec<f64> = Vec::new();
    for i in 0..4096 {
        let t = 2.0 * dsp::PI * (i as f64) / (rate as f64);
        samples.push(0.6 * sin(t * 220.0) + 0.2 * sin(t * 3520.0));
    }
    let loud = dsp::Spectrum::new(4096).of(&samples);
    for x in dsp::bands(&loud, rate, 16, 50.0, 12800.0) {
        let height = (dsp::decibels(x, -60.0) + 60.0) as i64;
        println("|", "#".repeat(height / 2));
    }
}
```

## What there is

| Function | Gives |
|---|---|
| `dsp::Spectrum::new(size: i64) -> Spectrum` | tables for `size` samples, a power of two. Keep it for the next ones |
| `spectrum.of(&samples) -> Vec<f64>` | `size / 2 + 1` values. Value `i` is the height of the wave with `i * rate / size` Hertz: a sine from -1 to 1 gives 1. The last `size` samples count; before too few there is silence |
| `dsp::bands(&spectrum, rate: i64, count: i64, low: f64, high: f64) -> Vec<f64>` | the loudest value of each of `count` bands from `low` to `high` Hertz, each as many times higher than the one before |
| `dsp::decibels(x: f64, least: f64) -> f64` | 0 for 1, about -6 for half of it, never less than `least` |
| `dsp::hann(size: i64) -> Vec<f64>` | the window that `Spectrum` uses |
| `dsp::Fft::new(size: i64) -> Fft` | the transform itself, for a power of two |
| `fft.forward(&mut re, &mut im)`, `fft.inverse(&mut re, &mut im)` | complex numbers in place. `inverse` undoes `forward` |

A size that is no power of two stops the program, and so do vectors of another length than the size.

A tone between two frequencies of the spectrum shows in both, lower than it is: up to 15% with this window.

## Speed

`spectrum.of` takes 77 µs for 4,096 samples, on an Apple M5 Pro: the mean of 2,000 calls in one program built with
`krait run`. At 60 pictures in a second that is half a percent of one core.

## Tests

`krait test tests/dsp_test.kr`, in the folder of the package. The transform is compared with the sum that defines it, for
all sizes from 1 to 512 and random numbers, and the logarithm with that of C.

## Versions

- 0.1.0: the first one.
