//! Local, deterministic PCA of a bounded sample. Run on a background thread.

const LIMIT: usize = 600;

pub struct Sample {
    pub vector: Vec<f32>,
    pub today: bool,
}

// The caller supplies a stable ordering. Spread each day's quota evenly across
// that ordering, keeping every new entry when there is room for it.
fn sample(rows: Vec<Sample>) -> Vec<Sample> {
    if rows.len() <= LIMIT {
        return rows;
    }
    let today = rows.iter().filter(|row| row.today).count();
    let count = [rows.len() - today, today];
    let new = today.min(LIMIT);
    let quota = [LIMIT - new, new];
    let mut carry = count.map(|n| n / 2);
    let mut selected = Vec::with_capacity(LIMIT);
    for row in rows {
        let i = usize::from(row.today);
        carry[i] += quota[i];
        if carry[i] >= count[i] {
            carry[i] -= count[i];
            selected.push(row);
        }
    }
    selected
}

fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

fn add_scaled(dst: &mut [f64], src: &[f64], weight: f64) {
    for (x, y) in dst.iter_mut().zip(src) {
        *x += weight * y;
    }
}

fn center(rows: &[Sample]) -> Vec<Vec<f64>> {
    let mut mean = vec![0.; rows[0].vector.len()];
    for row in rows {
        for (sum, value) in mean.iter_mut().zip(&row.vector) {
            *sum += f64::from(*value);
        }
    }
    for sum in &mut mean {
        *sum /= rows.len() as f64;
    }
    rows.iter()
        .map(|row| {
            row.vector
                .iter()
                .zip(&mean)
                .map(|(value, mean)| f64::from(*value) - mean)
                .collect()
        })
        .collect()
}

// Power iteration for XᵀX. Multiplying in two passes per row avoids a dense
// covariance matrix. Return the eigenvalue estimate to compare starting axes.
fn iterate(data: &[Vec<f64>], axis: &mut Vec<f64>, steps: usize) -> f64 {
    let norm = dot(axis, axis).sqrt();
    for value in axis.iter_mut() {
        *value /= norm;
    }
    let mut next = vec![0.; axis.len()];
    let mut estimate = 0.;
    for _ in 0..steps {
        next.fill(0.);
        for row in data {
            add_scaled(&mut next, row, dot(row, axis));
        }
        estimate = dot(&next, &next).sqrt();
        if estimate == 0. {
            break;
        }
        for x in &mut next {
            *x /= estimate;
        }
        let aligned = dot(&next, axis);
        std::mem::swap(axis, &mut next);
        if (1. - aligned).abs() < 1e-14 {
            break;
        }
    }
    estimate
}

// A residual row always supplies a nonzero start, even when leading
// dimensions are constant. A second dense start also sees high-variance
// directions orthogonal to that row (e.g. a single isolated outlier).
fn principal(data: &[Vec<f64>], tolerance: f64) -> Option<Vec<f64>> {
    let (energy, pivot) = data
        .iter()
        .map(|row| (dot(row, row), row))
        .max_by(|a, b| a.0.total_cmp(&b.0))?;
    if energy <= tolerance {
        return None;
    }
    let mut axis = pivot.clone();
    let mut dense: Vec<_> = (1..=axis.len())
        .map(|i| (i as f64 * 0.618_033_988_749_894_9).fract() - 0.5)
        .collect();
    if iterate(data, &mut dense, 6) > iterate(data, &mut axis, 6) {
        axis = dense;
    }
    iterate(data, &mut axis, 64);

    // Eigenvectors are defined up to sign. Make the largest loading positive.
    let largest = axis.iter().max_by(|a, b| a.abs().total_cmp(&b.abs()))?;
    if *largest < 0. {
        for value in &mut axis {
            *value = -*value;
        }
    }
    Some(axis)
}

/// Inputs are valid equal-length embeddings, ordered by a stable key. Keep a
/// single scale across all three axes to preserve relative distances.
pub fn project(rows: Vec<Sample>) -> Vec<(f64, f64, f64, bool)> {
    let rows = sample(rows);
    if rows.is_empty() {
        return vec![];
    }
    let mut data = center(&rows);
    let mut scores = vec![[0.; 3]; rows.len()];
    // Ignore roundoff left by deflation of a rank-one or rank-two cloud.
    let tolerance = data.iter().map(|r| dot(r, r)).sum::<f64>() * 1e-24;
    let mut scale = 0.0_f64;
    for component in 0..3 {
        let Some(axis) = principal(&data, tolerance) else {
            break;
        };
        for (row, score) in data.iter_mut().zip(&mut scores) {
            let value = dot(row, &axis);
            score[component] = value;
            scale = scale.max(value.abs());
            add_scaled(row, &axis, -value);
        }
    }
    if scale == 0. {
        scale = 1.;
    }
    scores
        .into_iter()
        .zip(rows)
        .map(|([x, y, z], row)| (x / scale, y / scale, z / scale, row.today))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(vector: Vec<f32>, today: bool) -> Sample {
        Sample { vector, today }
    }

    #[test]
    fn no_data_single_point_and_constant_cloud() {
        assert!(project(vec![]).is_empty());
        assert_eq!(
            project(vec![row(vec![1., 2.], true)]),
            vec![(0., 0., 0., true)]
        );
        let points = project((0..17).map(|_| row(vec![0.3; 512], false)).collect());
        assert_eq!(points, vec![(0., 0., 0., false); 17]);
    }

    #[test]
    fn rank_one_uses_only_one_axis_and_fixes_its_sign() {
        let a = row(vec![0., 0., 1.], true);
        let b = row(vec![0., 0., -1.], false);
        assert_eq!(
            project(vec![a, b]),
            vec![(1., 0., 0., true), (-1., 0., 0., false)]
        );
    }

    #[test]
    fn rotated_and_translated_cloud_is_centered_and_rank_two() {
        // Orthogonal axes (3,4) and (4,-3) with standard deviations in a 2:1 ratio.
        let points = project(vec![
            row(vec![16., 9.], false),
            row(vec![4., -7.], false),
            row(vec![14., -2.], true),
            row(vec![6., 4.], false),
        ]);
        let expected = [(1., 0.), (-1., 0.), (0., 0.5), (0., -0.5)];
        for ((x, y, z, _), (a, b)) in points.into_iter().zip(expected) {
            assert!((x - a).abs() < 1e-6 && (y - b).abs() < 1e-6);
            assert_eq!(z, 0.);
        }
    }

    #[test]
    fn pca_finds_three_distinct_axes_past_constant_features() {
        let cloud = || {
            [
                [4., 0., 0.],
                [-4., 0., 0.],
                [0., 2., 0.],
                [0., -2., 0.],
                [0., 0., 1.],
                [0., 0., -1.],
            ]
            .into_iter()
            .map(|tail| {
                let mut vector = vec![1e-30; 509];
                vector.extend(tail);
                row(vector, false)
            })
            .collect()
        };
        let points = project(cloud());
        assert_eq!(points, project(cloud()));
        let expected = [
            (1., 0., 0.),
            (-1., 0., 0.),
            (0., 0.5, 0.),
            (0., -0.5, 0.),
            (0., 0., 0.25),
            (0., 0., -0.25),
        ];
        for ((x, y, z, _), (a, b, c)) in points.into_iter().zip(expected) {
            assert!((x - a).abs() < 1e-6 && (y - b).abs() < 1e-6 && (z - c).abs() < 1e-6);
        }
    }

    #[test]
    fn an_isolated_long_row_does_not_hide_the_principal_direction() {
        let mut rows = vec![row(vec![3., 0.], false), row(vec![-3., 0.], false)];
        for _ in 0..10 {
            rows.push(row(vec![0., 2.], false));
            rows.push(row(vec![0., -2.], false));
        }
        let points = project(rows);
        assert!(points[0].0.abs() < 1e-6 && points[0].1 > 0.99);
        assert!(points[2].0 > 0.65 && points[2].1.abs() < 1e-6);
        assert!(points.iter().all(|point| point.2 == 0.));
    }

    #[test]
    fn sampling_keeps_recent_points_and_spans_each_group() {
        for today in [0, 1, 234, 600, 790, 1500] {
            let rows = (0..1500).map(|i| row(vec![i as f32], i < today)).collect();
            let selected = sample(rows);
            assert_eq!(selected.len(), LIMIT);
            assert_eq!(
                selected.iter().filter(|r| r.today).count(),
                today.min(LIMIT)
            );
            assert!(selected.windows(2).all(|p| p[0].vector[0] < p[1].vector[0]));
            if today == 1500 || today == 0 {
                assert!(selected.first().unwrap().vector[0] < 3.);
                assert!(selected.last().unwrap().vector[0] > 1496.);
            }
        }
    }

    #[test]
    fn five_thousand_embeddings_of_dimension_512() {
        let mut state = 42_u32;
        let mut value = || {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state as f32 / u32::MAX as f32 - 0.5) * 0.15
        };
        let rows = (0..5000)
            .map(|i| row((0..512).map(|_| value()).collect(), i % 20 == 0))
            .collect();
        let started = std::time::Instant::now();
        let points = project(rows);
        eprintln!("PCA (5000 x 512): {:?}", started.elapsed());
        assert_eq!(points.len(), LIMIT);
        assert_eq!(points.iter().filter(|p| p.3).count(), 250);
        for (x, y, z, _) in points {
            assert!([x, y, z].iter().all(|v| (-1.0..=1.0).contains(v)));
        }
    }
}
