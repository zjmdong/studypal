//! The native encoder belongs to the desktop app. Indexes store unit-length vectors.
pub const DIM: usize = 384;
pub type Vector = [f32; DIM];
#[derive(Clone, Copy)]
pub enum Input {
    Query,
    Passage,
}
impl Input {
    pub fn prefixed(self, text: &str) -> String {
        let prefix = match self {
            Self::Query => "query: ",
            Self::Passage => "passage: ",
        };
        format!("{prefix}{text}")
    }
}
pub trait Embedder: Send + Sync {
    fn version(&self) -> &str;
    /// CPU-bound. Call on a blocking worker.
    fn encode(&self, kind: Input, text: &str) -> anyhow::Result<Vector>;
}
pub fn normalize(v: &mut Vector) -> anyhow::Result<()> {
    let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    anyhow::ensure!(norm.is_finite() && norm > 0., "invalid embedding");
    for x in v {
        *x /= norm;
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn query_and_passage_prefixes_and_invalid_vectors() {
        assert_eq!(Input::Query.prefixed("题"), "query: 题");
        assert_eq!(Input::Passage.prefixed("题"), "passage: 题");
        assert!(normalize(&mut [0.; DIM]).is_err());
        assert!(normalize(&mut [f32::NAN; DIM]).is_err());
    }
}
