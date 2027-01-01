//! Parallel full-source verification for registered scanner rows. A checkpoint
//! only supplies speculative state: both ends of every segment are checked
//! before any identity evidence or edit metadata can be published.
use super::*;
use sha2::digest::common::hazmat::SerializableState;

pub(super) fn scan_layout(l: &Layout) -> bool {
    use ply::Scalar::*;
    let h = &l.h;
    let kinds = [
        F64, F64, F64, U8, U8, U8, U8, F32, U32, U32, U32, U32, I32, U32, F64, F64, F64,
    ];
    l.stride == 120
        && h.properties.len() == 27
        && l.xyz == [0, 1, 2]
        && h.properties
            .iter()
            .zip(kinds)
            .all(|(p, k)| std::mem::discriminant(&p.kind) == std::mem::discriminant(&k))
        && h.properties[17..].iter().all(|p| matches!(p.kind, U32))
        && [
            "source_index_low",
            "source_index_high",
            "edit_address_low",
            "edit_address_high",
            "label",
        ]
        .iter()
        .enumerate()
        .all(|(i, k)| h.property(k) == Some(8 + i))
        && [
            "source_index",
            "sourceIndex",
            "source_idx",
            "original_index",
        ]
        .iter()
        .all(|n| h.property(n).is_none())
        && ply::label_index(h).ok().flatten() == Some(12)
}

fn continuation(state: &[u8], bytes: u64) -> Result<Sha256> {
    // sha2 0.11 canonical state: 8 LE words, LE count of 64-byte
    // blocks, buffered length and zero-padded tail. Never import an
    // attacker-supplied length into the digest's padding arithmetic.
    let err = "Invalid OPT SHA-256 checkpoint";
    if state.len() != Sha256::new().serialize().len()
        || state[32..40] != (bytes / 64).to_le_bytes()
        || state[40] as u64 != bytes % 64
    {
        return Err(err.into());
    }
    let hash = <Sha256 as SerializableState>::deserialize(state.try_into().map_err(|_| err)?)
        .map_err(|_| err)?;
    if hash.serialize().as_slice() != state {
        return Err(err.into());
    }
    Ok(hash)
}

impl Index {
    pub(super) fn verify_segment(&self, i: usize, raw: &[u8]) -> Result<()> {
        self.verify_pages(i, raw, |_| Ok(()))
    }

    fn verify_pages(
        &self,
        i: usize,
        raw: &[u8],
        mut audit: impl FnMut(&[u8]) -> Result<()>,
    ) -> Result<()> {
        // Page boundaries are multiples of both the SHA block (64 bytes)
        // and the working row (120 bytes). Audit while the page is hot.
        const PAGE: usize = 256 * 120;
        let proof = self.stripes[i]
            .proof
            .as_ref()
            .ok_or("Missing OPT stripe SHA-256")?;
        if self.stripe_root.is_some() {
            let mut stripe = Sha256::new();
            for page in raw.chunks(PAGE) {
                stripe.update(page);
                audit(page)?;
            }
            if *proof != hex(stripe.finalize()) {
                return Err("OPT stripe SHA-256 mismatch".into());
            }
            return Ok(());
        }
        let state = &self.continuations[i];
        let mut h = if i == 0 {
            let mut first = Sha256::new();
            first.update(self.header.as_bytes());
            if first.serialize().as_slice() != state {
                return Err("OPT header checkpoint mismatch".into());
            }
            first
        } else {
            continuation(
                state,
                self.header.len() as u64 + self.stripes[i].first * 120,
            )?
        };
        // Feed both digests while the page is hot. The ordered continuation
        // proves the flat SHA and the independent proof binds sparse edits.
        let mut stripe = Sha256::new();
        for page in raw.chunks(PAGE) {
            h.update(page);
            stripe.update(page);
            audit(page)?;
        }
        if *proof != hex(stripe.finalize()) {
            return Err("OPT stripe SHA-256 mismatch".into());
        }
        let valid = match self.continuations.get(i + 1) {
            Some(next) => h.serialize().as_slice() == next,
            None => hex(h.finalize()) == self.sha256,
        };
        if !valid {
            return Err("OPT logical SHA-256 chain mismatch".into());
        }
        Ok(())
    }
}
