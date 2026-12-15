//! Python `random.Random(seed)` 兼容实现（MT19937 + Python 的播种与取数语义）。
//!
//! 济南版的排期、模板生成、示例数据都依赖 Python 随机数序列的可复现性，
//! 1:1 复刻要求 `choice`/`randint`/`randrange`/`shuffle`/`random` 与 CPython
//! 逐位一致。测试向量来自 CPython 3.13 实测。

const N: usize = 624;
const M: usize = 397;
const MATRIX_A: u32 = 0x9908b0df;
const UPPER_MASK: u32 = 0x8000_0000;
const LOWER_MASK: u32 = 0x7fff_ffff;

pub struct PyRandom {
    state: [u32; N],
    index: usize,
}

impl PyRandom {
    pub fn new(seed: u64) -> Self {
        let mut rng = Self {
            state: [0; N],
            index: N,
        };
        rng.init_by_array(&seed_to_key(seed));
        rng
    }

    fn init_genrand(&mut self, s: u32) {
        self.state[0] = s;
        for i in 1..N {
            self.state[i] = 1812433253u32
                .wrapping_mul(self.state[i - 1] ^ (self.state[i - 1] >> 30))
                .wrapping_add(i as u32);
        }
        self.index = N;
    }

    fn init_by_array(&mut self, key: &[u32]) {
        self.init_genrand(19650218);
        let mut i = 1usize;
        let mut j = 0usize;
        for _ in 0..(N.max(key.len())) {
            let prev = self.state[i - 1];
            self.state[i] ^= (prev ^ (prev >> 30)).wrapping_mul(1664525);
            self.state[i] = self.state[i].wrapping_add(key[j]).wrapping_add(j as u32);
            i += 1;
            j += 1;
            if i >= N {
                self.state[0] = self.state[N - 1];
                i = 1;
            }
            if j >= key.len() {
                j = 0;
            }
        }
        for _ in 0..(N - 1) {
            let prev = self.state[i - 1];
            self.state[i] ^= (prev ^ (prev >> 30)).wrapping_mul(1566083941);
            self.state[i] = self.state[i].wrapping_sub(i as u32);
            i += 1;
            if i >= N {
                self.state[0] = self.state[N - 1];
                i = 1;
            }
        }
        self.state[0] = 0x8000_0000;
        self.index = N;
    }

    fn twist(&mut self) {
        for i in 0..N {
            let x = (self.state[i] & UPPER_MASK) | (self.state[(i + 1) % N] & LOWER_MASK);
            let mut x_a = x >> 1;
            if x & 1 != 0 {
                x_a ^= MATRIX_A;
            }
            self.state[i] = self.state[(i + M) % N] ^ x_a;
        }
        self.index = 0;
    }

    pub fn genrand_int32(&mut self) -> u32 {
        if self.index >= N {
            self.twist();
        }
        let mut y = self.state[self.index];
        self.index += 1;
        y ^= y >> 11;
        y ^= (y << 7) & 0x9d2c_5680;
        y ^= (y << 15) & 0xefc6_0000;
        y ^= y >> 18;
        y
    }

    /// CPython `getrandbits(k)`：k<=32 取高位；k>32 按小端拼字。
    pub fn getrandbits(&mut self, k: usize) -> u64 {
        if k == 0 {
            return 0;
        }
        if k <= 32 {
            return (self.genrand_int32() >> (32 - k)) as u64;
        }
        // 调用方实际只用 k<=7（_randbelow 的小区间）；k>32 时按小端拼字取低 64 位。
        let words = k.div_ceil(32);
        let mut result: u64 = 0;
        for i in 0..words {
            let r = self.genrand_int32();
            let shift = 32 * i;
            if i == words - 1 {
                let remaining = k - 32 * (words - 1);
                let v = (r >> (32 - remaining)) as u64;
                if shift < 64 {
                    result |= v.wrapping_shl(shift as u32);
                }
            } else if shift < 64 {
                result |= (r as u64) << shift;
            }
        }
        result
    }

    /// CPython `_randbelow_with_getrandbits`。
    pub fn randbelow(&mut self, n: usize) -> usize {
        if n == 0 {
            return 0;
        }
        let k = bit_length(n);
        loop {
            let r = self.getrandbits(k) as usize;
            if r < n {
                return r;
            }
        }
    }

    pub fn randrange(&mut self, start: usize, stop: Option<usize>) -> usize {
        match stop {
            None => self.randbelow(start),
            Some(stop) => start + self.randbelow(stop - start),
        }
    }

    /// Python `randint(a, b)` = `randrange(a, b + 1)`。
    pub fn randint(&mut self, a: i64, b: i64) -> i64 {
        let width = (b - a + 1) as usize;
        a + self.randbelow(width) as i64
    }

    pub fn choice<'a, T>(&mut self, seq: &'a [T]) -> &'a T {
        &seq[self.randbelow(seq.len())]
    }

    pub fn shuffle<T>(&mut self, seq: &mut [T]) {
        for i in (1..seq.len()).rev() {
            let j = self.randbelow(i + 1);
            seq.swap(i, j);
        }
    }

    /// CPython `random()`。
    pub fn random(&mut self) -> f64 {
        let a = self.genrand_int32() >> 5;
        let b = self.genrand_int32() >> 6;
        ((a as f64) * 67108864.0 + (b as f64)) / 9007199254740992.0
    }
}

fn bit_length(mut n: usize) -> usize {
    let mut bits = 0;
    while n > 0 {
        bits += 1;
        n >>= 1;
    }
    bits
}

fn seed_to_key(seed: u64) -> Vec<u32> {
    if seed == 0 {
        return vec![0];
    }
    let mut key = Vec::new();
    let mut value = seed;
    while value > 0 {
        key.push((value & 0xffff_ffff) as u32);
        value >>= 32;
    }
    key
}

#[cfg(test)]
mod tests {
    use super::*;

    fn choice10(seed: u64, n: usize) -> Vec<usize> {
        let mut r = PyRandom::new(seed);
        (0..n)
            .map(|_| *r.choice(&[0usize, 1, 2, 3, 4, 5, 6, 7, 8, 9]))
            .collect()
    }

    #[test]
    fn matches_cpython_seed42() {
        assert_eq!(choice10(42, 6), vec![1, 0, 4, 3, 3, 2]);
        let mut r = PyRandom::new(42);
        assert_eq!(
            (0..3).map(|_| r.randint(120, 220)).collect::<Vec<_>>(),
            vec![201, 134, 123]
        );
        let mut r = PyRandom::new(42);
        assert_eq!(r.random(), 0.6394267984578837);
    }

    #[test]
    fn matches_cpython_other_seeds() {
        assert_eq!(choice10(1, 6), vec![2, 9, 1, 4, 1, 7]);
        assert_eq!(choice10(7, 6), vec![5, 2, 6, 0, 1, 8]);
        assert_eq!(choice10(20260301, 6), vec![4, 2, 2, 4, 9, 6]);
        assert_eq!(choice10(0, 6), vec![6, 6, 0, 4, 8, 7]);
        assert_eq!(choice10(123456789, 6), vec![7, 8, 9, 6, 4, 7]);
    }

    #[test]
    fn matches_cpython_shuffle_and_randrange() {
        let mut r = PyRandom::new(42);
        let mut v: Vec<usize> = (0..10).collect();
        r.shuffle(&mut v);
        assert_eq!(v, vec![7, 3, 2, 8, 5, 6, 9, 4, 0, 1]);

        let mut r = PyRandom::new(1);
        assert_eq!(
            (0..5).map(|_| r.randrange(10, None)).collect::<Vec<_>>(),
            vec![2, 9, 1, 4, 1]
        );

        let mut r = PyRandom::new(20260301);
        assert_eq!(
            (0..4).map(|_| r.randrange(28, None)).collect::<Vec<_>>(),
            vec![9, 26, 21, 4]
        );
    }
}
