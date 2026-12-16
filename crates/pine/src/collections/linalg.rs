//! Dense linear algebra on row-major `f64` matrices for `matrix.*`.
//! Written from the textbook algorithms: LU with partial pivoting
//! (determinant, inverse), one-sided Jacobi SVD (pseudo-inverse, rank),
//! cyclic Jacobi rotations for symmetric eigenproblems, and the shifted
//! Hessenberg QR algorithm plus inverse iteration for general matrices.

/// A row-major matrix of `f64`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct M {
    pub r: usize,
    pub c: usize,
    pub d: Vec<f64>,
}

impl M {
    pub fn zeros(r: usize, c: usize) -> M {
        M {
            r,
            c,
            d: vec![0.0; r * c],
        }
    }

    pub fn identity(n: usize) -> M {
        let mut m = M::zeros(n, n);
        for i in 0..n {
            m.d[i * n + i] = 1.0;
        }
        m
    }

    pub fn at(&self, i: usize, j: usize) -> f64 {
        self.d[i * self.c + j]
    }

    fn set(&mut self, i: usize, j: usize, v: f64) {
        self.d[i * self.c + j] = v;
    }

    pub fn transpose(&self) -> M {
        let mut t = M::zeros(self.c, self.r);
        for i in 0..self.r {
            for j in 0..self.c {
                t.set(j, i, self.at(i, j));
            }
        }
        t
    }

    pub fn mul(&self, o: &M) -> M {
        let mut out = M::zeros(self.r, o.c);
        for i in 0..self.r {
            for k in 0..self.c {
                let a = self.at(i, k);
                if a == 0.0 {
                    continue;
                }
                for j in 0..o.c {
                    out.d[i * o.c + j] += a * o.at(k, j);
                }
            }
        }
        out
    }

    fn max_abs(&self) -> f64 {
        self.d.iter().fold(0.0, |m, x| m.max(x.abs()))
    }
}

/// LU decomposition with partial pivoting: `(lu, perm, sign)`, or `None`
/// for a singular matrix.
fn lu(a: &M) -> Option<(M, Vec<usize>, f64)> {
    let n = a.r;
    let mut m = a.clone();
    let mut perm: Vec<usize> = (0..n).collect();
    let mut sign = 1.0;
    let tol = 1e-12 * m.max_abs().max(1e-300);
    for k in 0..n {
        let p = (k..n).max_by(|&x, &y| m.at(x, k).abs().total_cmp(&m.at(y, k).abs()))?;
        if m.at(p, k).abs() <= tol {
            return None;
        }
        if p != k {
            for j in 0..n {
                m.d.swap(k * n + j, p * n + j);
            }
            perm.swap(k, p);
            sign = -sign;
        }
        for i in k + 1..n {
            let f = m.at(i, k) / m.at(k, k);
            m.set(i, k, f);
            for j in k + 1..n {
                let v = m.at(i, j) - f * m.at(k, j);
                m.set(i, j, v);
            }
        }
    }
    Some((m, perm, sign))
}

/// Determinant of a square matrix (`0` when singular).
pub(crate) fn det(a: &M) -> f64 {
    if a.r == 0 {
        return 1.0;
    }
    match lu(a) {
        Some((m, _, sign)) => (0..a.r).fold(sign, |p, i| p * m.at(i, i)),
        None => 0.0,
    }
}

/// Inverse of a square matrix, `None` when singular.
pub(crate) fn inv(a: &M) -> Option<M> {
    let n = a.r;
    let (m, perm, _) = lu(a)?;
    let mut out = M::zeros(n, n);
    for col in 0..n {
        // Solve L U x = P e_col.
        let mut x: Vec<f64> = (0..n)
            .map(|i| if perm[i] == col { 1.0 } else { 0.0 })
            .collect();
        for i in 0..n {
            for j in 0..i {
                x[i] -= m.at(i, j) * x[j];
            }
        }
        for i in (0..n).rev() {
            for j in i + 1..n {
                x[i] -= m.at(i, j) * x[j];
            }
            x[i] /= m.at(i, i);
        }
        for (i, v) in x.into_iter().enumerate() {
            out.set(i, col, v);
        }
    }
    Some(out)
}

/// Thin SVD `a = u · diag(s) · vᵀ` by one-sided Jacobi rotations
/// (for `r >= c`; callers transpose wide matrices).
fn svd_tall(a: &M) -> (M, Vec<f64>, M) {
    let (r, c) = (a.r, a.c);
    let mut u = a.clone();
    let mut v = M::identity(c);
    for _sweep in 0..60 {
        let mut rotated = false;
        for p in 0..c {
            for q in p + 1..c {
                let (mut alpha, mut beta, mut gamma) = (0.0, 0.0, 0.0);
                for i in 0..r {
                    let (x, y) = (u.at(i, p), u.at(i, q));
                    alpha += x * x;
                    beta += y * y;
                    gamma += x * y;
                }
                if gamma.abs() <= 1e-15 * (alpha * beta).sqrt() || gamma == 0.0 {
                    continue;
                }
                rotated = true;
                let zeta = (beta - alpha) / (2.0 * gamma);
                let t = zeta.signum() / (zeta.abs() + (1.0 + zeta * zeta).sqrt());
                let t = if zeta == 0.0 { 1.0 } else { t };
                let cs = 1.0 / (1.0 + t * t).sqrt();
                let sn = cs * t;
                for i in 0..r {
                    let (x, y) = (u.at(i, p), u.at(i, q));
                    u.set(i, p, cs * x - sn * y);
                    u.set(i, q, sn * x + cs * y);
                }
                for i in 0..c {
                    let (x, y) = (v.at(i, p), v.at(i, q));
                    v.set(i, p, cs * x - sn * y);
                    v.set(i, q, sn * x + cs * y);
                }
            }
        }
        if !rotated {
            break;
        }
    }
    let mut s = vec![0.0; c];
    for (j, sj) in s.iter_mut().enumerate() {
        let norm = (0..r).map(|i| u.at(i, j).powi(2)).sum::<f64>().sqrt();
        *sj = norm;
        if norm > 0.0 {
            for i in 0..r {
                let x = u.at(i, j) / norm;
                u.set(i, j, x);
            }
        }
    }
    (u, s, v)
}

fn svd(a: &M) -> (M, Vec<f64>, M) {
    if a.r >= a.c {
        svd_tall(a)
    } else {
        let (u, s, v) = svd_tall(&a.transpose());
        (v, s, u)
    }
}

fn svd_tol(a: &M, s: &[f64]) -> f64 {
    let smax = s.iter().fold(0.0f64, |m, x| m.max(*x));
    a.r.max(a.c) as f64 * f64::EPSILON * smax
}

/// Moore–Penrose pseudo-inverse.
pub(crate) fn pinv(a: &M) -> M {
    let (u, s, v) = svd(a);
    let tol = svd_tol(a, &s);
    let k = s.len();
    let mut out = M::zeros(a.c, a.r);
    for i in 0..a.c {
        for j in 0..a.r {
            let mut x = 0.0;
            for (l, &sl) in s.iter().enumerate().take(k) {
                if sl > tol {
                    x += v.at(i, l) * u.at(j, l) / sl;
                }
            }
            out.set(i, j, x);
        }
    }
    out
}

/// Number of singular values above the tolerance.
pub(crate) fn rank(a: &M) -> usize {
    if a.r == 0 || a.c == 0 {
        return 0;
    }
    let (_, s, _) = svd(a);
    let tol = svd_tol(a, &s);
    s.iter().filter(|&&x| x > tol).count()
}

fn is_symmetric(a: &M) -> bool {
    let tol = 1e-12 * a.max_abs().max(1.0);
    (0..a.r).all(|i| (0..i).all(|j| (a.at(i, j) - a.at(j, i)).abs() <= tol))
}

/// Eigen-decomposition of a symmetric matrix by cyclic Jacobi rotations.
fn jacobi_eigen(a: &M) -> (Vec<f64>, M) {
    let n = a.r;
    let mut m = a.clone();
    let mut v = M::identity(n);
    for _sweep in 0..100 {
        let off: f64 = (0..n)
            .flat_map(|i| (0..n).filter(move |&j| j != i).map(move |j| (i, j)))
            .map(|(i, j)| m.at(i, j).powi(2))
            .sum();
        if off < 1e-30 {
            break;
        }
        for p in 0..n {
            for q in p + 1..n {
                let apq = m.at(p, q);
                if apq.abs() < 1e-300 {
                    continue;
                }
                let theta = (m.at(q, q) - m.at(p, p)) / (2.0 * apq);
                let t = theta.signum() / (theta.abs() + (theta * theta + 1.0).sqrt());
                let t = if theta == 0.0 { 1.0 } else { t };
                let c = 1.0 / (t * t + 1.0).sqrt();
                let s = t * c;
                for k in 0..n {
                    let (mkp, mkq) = (m.at(k, p), m.at(k, q));
                    m.set(k, p, c * mkp - s * mkq);
                    m.set(k, q, s * mkp + c * mkq);
                }
                for k in 0..n {
                    let (mpk, mqk) = (m.at(p, k), m.at(q, k));
                    m.set(p, k, c * mpk - s * mqk);
                    m.set(q, k, s * mpk + c * mqk);
                }
                for k in 0..n {
                    let (vkp, vkq) = (v.at(k, p), v.at(k, q));
                    v.set(k, p, c * vkp - s * vkq);
                    v.set(k, q, s * vkp + c * vkq);
                }
            }
        }
    }
    ((0..n).map(|i| m.at(i, i)).collect(), v)
}

/// Eigenvalues of a general real matrix by the shifted QR algorithm on its
/// Hessenberg form. Complex pairs give their real part (twice).
fn qr_eigenvalues(a: &M) -> Vec<f64> {
    let n = a.r;
    let mut h = a.clone();
    // Reduce to upper Hessenberg form with Householder reflections.
    for k in 0..n.saturating_sub(2) {
        let alpha: f64 = (k + 1..n).map(|i| h.at(i, k).powi(2)).sum::<f64>().sqrt();
        if alpha == 0.0 {
            continue;
        }
        let alpha = if h.at(k + 1, k) > 0.0 { -alpha } else { alpha };
        let mut v = vec![0.0; n];
        v[k + 1] = h.at(k + 1, k) - alpha;
        for (i, vi) in v.iter_mut().enumerate().skip(k + 2) {
            *vi = h.at(i, k);
        }
        let vn: f64 = v.iter().map(|x| x * x).sum();
        if vn == 0.0 {
            continue;
        }
        // H = (I - 2vvᵀ/vᵀv) H (I - 2vvᵀ/vᵀv)
        for j in 0..n {
            let dot: f64 = (k + 1..n).map(|i| v[i] * h.at(i, j)).sum();
            for (i, vi) in v.iter().enumerate().skip(k + 1) {
                let x = h.at(i, j) - 2.0 * vi * dot / vn;
                h.set(i, j, x);
            }
        }
        for i in 0..n {
            let dot: f64 = (k + 1..n).map(|j| h.at(i, j) * v[j]).sum();
            for (j, vj) in v.iter().enumerate().skip(k + 1) {
                let x = h.at(i, j) - 2.0 * dot * vj / vn;
                h.set(i, j, x);
            }
        }
    }
    let mut out = Vec::with_capacity(n);
    let mut hi = n;
    let mut iters = 0;
    while hi > 0 {
        if hi == 1 {
            out.push(h.at(0, 0));
            hi = 0;
            continue;
        }
        let l = hi - 1;
        let scale = h.at(l, l).abs() + h.at(l - 1, l - 1).abs();
        if h.at(l, l - 1).abs() <= 1e-14 * scale.max(1e-300) || iters > 500 {
            if iters > 500 {
                // Treat the trailing 2×2 block as converged.
                push_2x2(&h, l, &mut out);
                hi -= 2;
            } else {
                out.push(h.at(l, l));
                hi -= 1;
            }
            iters = 0;
            continue;
        }
        if l >= 1
            && (l == 1
                || h.at(l - 1, l - 2).abs()
                    <= 1e-14 * (h.at(l - 1, l - 1).abs() + h.at(l - 2, l - 2).abs()))
        {
            // A deflated 2×2 block: solve it directly when its eigenvalues
            // are complex, otherwise keep iterating.
            let (a, b, c, d) = (
                h.at(l - 1, l - 1),
                h.at(l - 1, l),
                h.at(l, l - 1),
                h.at(l, l),
            );
            let disc = (a - d).powi(2) / 4.0 + b * c;
            if disc < 0.0 {
                let re = (a + d) / 2.0;
                out.push(re);
                out.push(re);
                hi -= 2;
                iters = 0;
                continue;
            }
        }
        // Wilkinson shift from the trailing 2×2 block.
        let (a, b, c, d) = (
            h.at(l - 1, l - 1),
            h.at(l - 1, l),
            h.at(l, l - 1),
            h.at(l, l),
        );
        let tr = a + d;
        let disc = (a - d).powi(2) / 4.0 + b * c;
        let mu = if disc >= 0.0 {
            let r1 = tr / 2.0 + disc.sqrt();
            let r2 = tr / 2.0 - disc.sqrt();
            if (r1 - d).abs() < (r2 - d).abs() {
                r1
            } else {
                r2
            }
        } else {
            d
        };
        let mu = if iters % 11 == 10 {
            mu + h.at(l, l - 1).abs()
        } else {
            mu
        };
        qr_step(&mut h, hi, mu);
        iters += 1;
    }
    out
}

fn push_2x2(h: &M, l: usize, out: &mut Vec<f64>) {
    let (a, b, c, d) = (
        h.at(l - 1, l - 1),
        h.at(l - 1, l),
        h.at(l, l - 1),
        h.at(l, l),
    );
    let tr = a + d;
    let disc = (a - d).powi(2) / 4.0 + b * c;
    if disc >= 0.0 {
        out.push(tr / 2.0 + disc.sqrt());
        out.push(tr / 2.0 - disc.sqrt());
    } else {
        out.push(tr / 2.0);
        out.push(tr / 2.0);
    }
}

/// One shifted QR step on the leading `n×n` block of a Hessenberg matrix
/// (Givens rotations).
fn qr_step(h: &mut M, n: usize, mu: f64) {
    let full = h.c;
    for i in 0..n {
        let x = h.at(i, i) - mu;
        h.set(i, i, x);
    }
    let mut rots = Vec::with_capacity(n);
    for k in 0..n - 1 {
        let (a, b) = (h.at(k, k), h.at(k + 1, k));
        let r = a.hypot(b);
        let (c, s) = if r == 0.0 { (1.0, 0.0) } else { (a / r, b / r) };
        rots.push((c, s));
        for j in 0..full {
            let (x, y) = (h.at(k, j), h.at(k + 1, j));
            h.set(k, j, c * x + s * y);
            h.set(k + 1, j, -s * x + c * y);
        }
    }
    for (k, (c, s)) in rots.into_iter().enumerate() {
        for i in 0..full.min(n) {
            let (x, y) = (h.at(i, k), h.at(i, k + 1));
            h.set(i, k, c * x + s * y);
            h.set(i, k + 1, -s * x + c * y);
        }
    }
    for i in 0..n {
        let x = h.at(i, i) + mu;
        h.set(i, i, x);
    }
}

/// Eigenvector for eigenvalue `lambda` by inverse iteration.
fn inverse_iteration(a: &M, lambda: f64) -> Vec<f64> {
    let n = a.r;
    let scale = a.max_abs().max(1.0);
    let mut shifted = a.clone();
    let eps = 1e-10 * scale;
    for i in 0..n {
        let x = shifted.at(i, i) - lambda - eps;
        shifted.set(i, i, x);
    }
    let mut x = vec![1.0; n];
    let Some(inv) = inv(&shifted) else {
        return x;
    };
    for _ in 0..50 {
        let y: Vec<f64> = (0..n)
            .map(|i| (0..n).map(|j| inv.at(i, j) * x[j]).sum())
            .collect();
        let norm = y.iter().map(|v| v * v).sum::<f64>().sqrt();
        if norm == 0.0 || !norm.is_finite() {
            break;
        }
        x = y.into_iter().map(|v| v / norm).collect();
    }
    x
}

/// Normalises a vector to unit length with its largest-magnitude
/// component positive (a deterministic sign).
fn normalise(v: &mut [f64]) {
    let norm = v.iter().map(|x| x * x).sum::<f64>().sqrt();
    if norm > 0.0 {
        v.iter_mut().for_each(|x| *x /= norm);
    }
    let big = v
        .iter()
        .copied()
        .fold(0.0f64, |m, x| if x.abs() > m.abs() + 1e-12 { x } else { m });
    if big < 0.0 {
        v.iter_mut().for_each(|x| *x = -*x);
    }
}

/// Eigenvalues sorted from largest to smallest, and the matching unit
/// eigenvectors as the columns of a matrix.
pub(crate) fn eigen(a: &M) -> (Vec<f64>, M) {
    let n = a.r;
    let (mut vals, vecs) = if is_symmetric(a) {
        jacobi_eigen(a)
    } else {
        let vals = qr_eigenvalues(a);
        let mut vecs = M::zeros(n, n);
        for (j, &l) in vals.iter().enumerate() {
            for (i, x) in inverse_iteration(a, l).into_iter().enumerate() {
                vecs.set(i, j, x);
            }
        }
        (vals, vecs)
    };
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&x, &y| vals[y].total_cmp(&vals[x]));
    let mut out = M::zeros(n, n);
    for (j, &src) in order.iter().enumerate() {
        let mut col: Vec<f64> = (0..n).map(|i| vecs.at(i, src)).collect();
        normalise(&mut col);
        for (i, x) in col.into_iter().enumerate() {
            out.set(i, j, x);
        }
    }
    vals = order.iter().map(|&i| vals[i]).collect();
    (vals, out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(r: usize, c: usize, d: &[f64]) -> M {
        M {
            r,
            c,
            d: d.to_vec(),
        }
    }

    fn close(a: &[f64], b: &[f64]) {
        assert_eq!(a.len(), b.len());
        for (x, y) in a.iter().zip(b) {
            assert!((x - y).abs() < 1e-9, "{a:?} vs {b:?}");
        }
    }

    #[test]
    fn determinant_and_inverse() {
        let a = m(3, 3, &[2.0, -1.0, 0.0, -1.0, 2.0, -1.0, 0.0, -1.0, 2.0]);
        assert!((det(&a) - 4.0).abs() < 1e-12);
        let i = inv(&a).unwrap();
        close(&i.d, &[0.75, 0.5, 0.25, 0.5, 1.0, 0.5, 0.25, 0.5, 0.75]);
        close(&a.mul(&i).d, &M::identity(3).d);
        assert!(inv(&m(2, 2, &[1.0, 2.0, 2.0, 4.0])).is_none());
        assert_eq!(det(&m(2, 2, &[1.0, 2.0, 2.0, 4.0])), 0.0);
        assert!((det(&m(2, 2, &[0.0, 1.0, 1.0, 0.0])) + 1.0).abs() < 1e-12);
    }

    #[test]
    fn pseudo_inverse_and_rank() {
        // pinv of a column vector [1, 2]ᵀ is [1/5, 2/5].
        close(&pinv(&m(2, 1, &[1.0, 2.0])).d, &[0.2, 0.4]);
        // Rank-1 2×2 [[1,2],[2,4]]: pinv = A / 25.
        close(
            &pinv(&m(2, 2, &[1.0, 2.0, 2.0, 4.0])).d,
            &[0.04, 0.08, 0.08, 0.16],
        );
        // Wide matrix: pinv([[1, 0, 1]]) = [0.5, 0, 0.5]ᵀ.
        close(&pinv(&m(1, 3, &[1.0, 0.0, 1.0])).d, &[0.5, 0.0, 0.5]);
        assert_eq!(rank(&m(2, 2, &[1.0, 2.0, 2.0, 4.0])), 1);
        assert_eq!(rank(&M::identity(4)), 4);
        assert_eq!(rank(&m(2, 3, &[1.0, 2.0, 3.0, 2.0, 4.0, 6.0])), 1);
    }

    #[test]
    fn eigen_symmetric_and_general() {
        let (vals, vecs) = eigen(&m(2, 2, &[2.0, 1.0, 1.0, 2.0]));
        close(&vals, &[3.0, 1.0]);
        let s = 0.5f64.sqrt();
        close(&vecs.d, &[s, s, s, -s]);
        // Non-symmetric with real eigenvalues 5 and 2: [[4, 1], [2, 3]].
        let a = m(2, 2, &[4.0, 1.0, 2.0, 3.0]);
        let (vals, vecs) = eigen(&a);
        close(&vals, &[5.0, 2.0]);
        // A v = λ v for each column.
        for (j, l) in vals.iter().enumerate() {
            let v = [vecs.at(0, j), vecs.at(1, j)];
            let av = [4.0 * v[0] + v[1], 2.0 * v[0] + 3.0 * v[1]];
            close(&av, &[l * v[0], l * v[1]]);
        }
        // 3×3 upper triangular: eigenvalues are the diagonal.
        let (vals, _) = eigen(&m(3, 3, &[1.0, 2.0, 3.0, 0.0, 4.0, 5.0, 0.0, 0.0, 6.0]));
        close(&vals, &[6.0, 4.0, 1.0]);
    }
}
