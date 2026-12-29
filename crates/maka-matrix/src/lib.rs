//! ضرب وزن‌های چهاربیتی، همان‌طور که در فایل مدل هستند.
//!
//! هر ۳۲ وزن پشت سر هم یک ضریب دارند. ورودی به عددهای شانزده‌بیتی گرد می‌شود که خطایش از گرد
//! شدن خود وزن‌ها خیلی کمتر است، و جمع‌ها دقیق می‌مانند.

const BLOCK: usize = 32;
/// بزرگ‌ترین عدد ورودی؛ ۳۲ بار ضرب در هشت و جمع هم در ۳۲ بیت جا می‌شود.
const TOP: f32 = 32_000.0;

/// هر سطر وزن‌های یک خروجی است.
pub struct Matrix {
    inputs: usize,
    values: Vec<i8>,
    scales: Vec<f32>,
    bias: Vec<f32>,
}

/// یک سطر ورودی، گردشده
pub struct Rounded {
    values: Vec<i16>,
    step: f32,
}

/// پردازنده دستورهایی را که ضرب سریع لازم دارد می‌شناسد.
#[cfg(target_arch = "x86_64")]
pub fn is_fast() -> bool {
    is_x86_feature_detected!("avx2") && is_x86_feature_detected!("fma")
}

impl Rounded {
    #[inline(always)]
    fn new(x: &[f32]) -> Self {
        let top = x.iter().fold(0.0f32, |t, v| t.max(v.abs()));
        let step = if top > 0.0 { top / TOP } else { 1.0 };
        let values = x.iter().map(|v| (v / step).round_ties_even() as i16);
        Self {
            values: values.collect(),
            step,
        }
    }

    /// هر `size` عدد یک سطر است.
    #[inline(always)]
    pub fn rows(x: &[f32], size: usize) -> Vec<Self> {
        x.chunks_exact(size).map(Self::new).collect()
    }
}

impl Matrix {
    /// `packed` دو وزن در هر بایت دارد؛ `None` یعنی اندازه‌ها با هم جور نیست.
    pub fn new(packed: &[u8], scales: Vec<f32>, bias: Vec<f32>) -> Option<Self> {
        let count = packed.len() * 2;
        let inputs = count.checked_div(bias.len())?;
        let whole = inputs > 0
            && inputs.is_multiple_of(BLOCK)
            && inputs * bias.len() == count
            && scales.len() * BLOCK == count;
        let halves = |b: &u8| [(b & 15) as i8 - 8, (b >> 4) as i8 - 8];
        whole.then(|| Self {
            inputs,
            values: packed.iter().flat_map(halves).collect(),
            scales,
            bias,
        })
    }

    /// وزن‌های اعشاری را هم به همین شکل درمی‌آورد، هر کدام هشت‌بیتی.
    pub fn from_floats(weights: &[f32], bias: Vec<f32>) -> Option<Self> {
        let inputs = weights.len().checked_div(bias.len())?;
        if inputs == 0 || !inputs.is_multiple_of(BLOCK) || inputs * bias.len() != weights.len() {
            return None;
        }
        let mut values = Vec::with_capacity(weights.len());
        let mut scales = Vec::with_capacity(weights.len() / BLOCK);
        for block in weights.as_chunks::<BLOCK>().0 {
            let top = block.iter().fold(0.0f32, |t, v| t.max(v.abs()));
            let step = if top > 0.0 { top / 127.0 } else { 1.0 };
            values.extend(block.iter().map(|v| (v / step).round() as i8));
            scales.push(step);
        }
        Some(Self {
            inputs,
            values,
            scales,
            bias,
        })
    }

    /// دو ماتریس که جمع جواب‌هایشان خیلی دقیق‌تر است: دومی جاماندهٔ گرد کردن اولی را دارد.
    pub fn pair_from_floats(weights: &[f32], bias: Vec<f32>) -> Option<[Self; 2]> {
        let outputs = bias.len();
        let first = Self::from_floats(weights, bias)?;
        let kept = first
            .values
            .as_chunks::<BLOCK>()
            .0
            .iter()
            .zip(&first.scales);
        let kept = kept.flat_map(|(block, scale)| block.map(|v| f32::from(v) * scale));
        let rest: Vec<f32> = weights.iter().zip(kept).map(|(w, k)| w - k).collect();
        let second = Self::from_floats(&rest, vec![0.0; outputs])?;
        Some([first, second])
    }

    pub fn inputs(&self) -> usize {
        self.inputs
    }

    pub fn outputs(&self) -> usize {
        self.bias.len()
    }

    /// هر سطر `x` جدا ضرب می‌شود.
    #[inline(always)]
    pub fn apply(&self, x: &[f32]) -> Vec<f32> {
        self.multiply(&Rounded::rows(x, self.inputs))
    }

    pub fn multiply(&self, rows: &[Rounded]) -> Vec<f32> {
        let mut out = vec![0.0; rows.len() * self.outputs()];
        #[cfg(target_arch = "x86_64")]
        if is_fast() {
            // SAFETY: همین حالا دیدیم که پردازنده این دستورها را دارد.
            unsafe { self.multiply_fast(rows, &mut out) };
            return out;
        }
        self.multiply_plain(rows, &mut out);
        out
    }

    fn row(&self, output: usize) -> (&[[i8; BLOCK]], &[f32]) {
        let values = &self.values[output * self.inputs..][..self.inputs];
        let blocks = self.inputs / BLOCK;
        let scales = &self.scales[output * blocks..][..blocks];
        (values.as_chunks().0, scales)
    }

    fn multiply_plain(&self, rows: &[Rounded], out: &mut [f32]) {
        for output in 0..self.outputs() {
            let (values, scales) = self.row(output);
            for (row, out) in rows.iter().zip(out.chunks_exact_mut(self.outputs())) {
                let blocks = row.values.as_chunks::<BLOCK>().0;
                let mut sum = 0.0;
                for ((x, w), scale) in blocks.iter().zip(values).zip(scales) {
                    let whole = x.iter().zip(w).map(|(x, w)| i32::from(*x) * i32::from(*w));
                    sum += whole.sum::<i32>() as f32 * scale;
                }
                out[output] = sum * row.step + self.bias[output];
            }
        }
    }

    /// همان ضرب، با دستورهای شانزده‌تایی پردازنده.
    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx2,fma")]
    fn multiply_fast(&self, rows: &[Rounded], out: &mut [f32]) {
        use std::arch::x86_64::*;
        /// چند خروجی که وزن‌هایشان با هم در حافظهٔ نهان پردازنده جا می‌شود
        const TOGETHER: usize = 16;
        /// چند سطر ورودی که با هم ضرب می‌شوند؛ پردازنده منتظر جمع قبلی نمی‌ماند.
        const ROWS: usize = 4;
        let width = self.outputs();
        for first in (0..width).step_by(TOGETHER) {
            let some = first..(first + TOGETHER).min(width);
            for (rows, out) in rows.chunks(ROWS).zip(out.chunks_mut(ROWS * width)) {
                // جای خالی چند سطر آخر با سطر اول پر می‌شود و جوابش کنار می‌رود.
                let xs: [&[[i16; BLOCK]]; ROWS] =
                    std::array::from_fn(|i| rows.get(i).unwrap_or(&rows[0]).values.as_chunks().0);
                for output in some.clone() {
                    let (values, scales) = self.row(output);
                    let mut sums = [_mm256_setzero_ps(); ROWS];
                    for (n, (w, scale)) in values.iter().zip(scales).enumerate() {
                        // SAFETY: آرایه درست ۳۲ عضو دارد و خواندن به هم‌ترازی نیاز ندارد.
                        let (w1, w2) = unsafe {
                            (
                                _mm256_cvtepi8_epi16(_mm_loadu_si128(w.as_ptr().cast())),
                                _mm256_cvtepi8_epi16(_mm_loadu_si128(w.as_ptr().add(16).cast())),
                            )
                        };
                        let scale = _mm256_set1_ps(*scale);
                        for (x, sum) in xs.iter().zip(&mut sums) {
                            let x = x[n].as_ptr();
                            // SAFETY: مثل بالا.
                            let (x1, x2) = unsafe {
                                (
                                    _mm256_loadu_si256(x.cast()),
                                    _mm256_loadu_si256(x.add(16).cast()),
                                )
                            };
                            let whole = _mm256_add_epi32(
                                _mm256_madd_epi16(x1, w1),
                                _mm256_madd_epi16(x2, w2),
                            );
                            *sum = _mm256_fmadd_ps(_mm256_cvtepi32_ps(whole), scale, *sum);
                        }
                    }
                    let pairs = rows.iter().zip(sums).zip(out.chunks_exact_mut(width));
                    for ((row, sum), out) in pairs {
                        let mut eight = [0.0f32; 8];
                        // SAFETY: آرایه درست هشت عضو دارد.
                        unsafe { _mm256_storeu_ps(eight.as_mut_ptr(), sum) };
                        out[output] = eight.iter().sum::<f32>() * row.step + self.bias[output];
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_ways_of_multiplying_agree_with_plain_floats() {
        let (inputs, outputs) = (64, 20);
        const ROWS: usize = 7;
        let packed: Vec<u8> = (0..inputs * outputs / 2)
            .map(|i| (i * 37 % 256) as u8)
            .collect();
        let scales: Vec<f32> = (0..inputs * outputs / BLOCK)
            .map(|i| 0.01 + i as f32 / 900.0)
            .collect();
        let bias: Vec<f32> = (0..outputs).map(|i| i as f32 / 7.0).collect();
        let matrix = Matrix::new(&packed, scales.clone(), bias.clone()).unwrap();
        assert_eq!((matrix.inputs(), matrix.outputs()), (inputs, outputs));
        let x: Vec<f32> = (0..inputs * ROWS)
            .map(|i| (i as f32 * 0.7).sin() * 5.0)
            .collect();
        let weight = |o: usize, i: usize| {
            let at = o * inputs + i;
            let half = packed[at / 2] >> (4 * (at % 2)) & 15;
            (f32::from(half) - 8.0) * scales[at / BLOCK]
        };
        let rows = Rounded::rows(&x, inputs);
        let mut plain = vec![0.0; ROWS * outputs];
        matrix.multiply_plain(&rows, &mut plain);
        for (n, (plain, fast)) in plain.iter().zip(matrix.apply(&x)).enumerate() {
            let (row, o) = (n / outputs, n % outputs);
            let real: f32 = (0..inputs)
                .map(|i| x[row * inputs + i] * weight(o, i))
                .sum();
            let real = real + bias[o];
            assert!((plain - real).abs() < 0.01, "{plain} {real}");
            assert!((fast - real).abs() < 0.01, "{fast} {real}");
        }
    }

    #[test]
    fn two_matrices_are_closer_to_the_real_answer_than_one() {
        let weights: Vec<f32> = (0..64 * 3).map(|i| (i as f32 * 1.3).sin()).collect();
        let x: Vec<f32> = (0..64).map(|i| (i as f32 * 0.7).cos()).collect();
        let [first, second] = Matrix::pair_from_floats(&weights, vec![0.5; 3]).unwrap();
        let (one, more) = (first.apply(&x), second.apply(&x));
        for (n, row) in weights.as_chunks::<64>().0.iter().enumerate() {
            let real = row.iter().zip(&x).map(|(a, b)| a * b).sum::<f32>() + 0.5;
            assert!((one[n] + more[n] - real).abs() < 1e-3);
        }
    }

    #[test]
    fn sizes_that_do_not_fit_are_refused() {
        assert!(Matrix::new(&[0; 32], vec![1.0; 2], vec![0.0; 3]).is_none());
        assert!(Matrix::new(&[0; 32], vec![1.0], vec![0.0]).is_none());
        assert!(Matrix::new(&[], vec![], vec![]).is_none());
        assert!(Matrix::from_floats(&[0.0; 40], vec![0.0; 2]).is_none());
    }
}
