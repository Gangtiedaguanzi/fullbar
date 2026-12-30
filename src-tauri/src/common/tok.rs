//! token 计数（各平台通用）。inp = 未缓存输入，cw = 缓存写入，cr = 缓存读取，out = 输出（含推理），rsn = 其中推理。

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Tok {
    pub inp: u64,
    pub cw: u64,
    pub cr: u64,
    pub out: u64,
    pub rsn: u64,
    /// 位 0 读取、位 1 写入。旧账本没有报告标记，不能把历史零当成已知零。
    #[serde(default = "unknown_cache", rename = "cacheMissing")]
    pub cache_missing: u8,
}

fn unknown_cache() -> u8 {
    3
}

pub fn cache_mask(read: Option<u64>, write: Option<u64>) -> u8 {
    u8::from(read.is_none()) | (u8::from(write.is_none()) << 1)
}

impl Tok {
    pub fn total(&self) -> u64 {
        self.inp + self.cw + self.cr + self.out
    }

    pub fn minus(&self, o: &Tok) -> Tok {
        Tok {
            inp: self.inp.saturating_sub(o.inp),
            cw: self.cw.saturating_sub(o.cw),
            cr: self.cr.saturating_sub(o.cr),
            out: self.out.saturating_sub(o.out),
            rsn: self.rsn.saturating_sub(o.rsn),
            cache_missing: self.cache_missing | o.cache_missing,
        }
    }

    pub fn add(&mut self, o: &Tok) {
        self.inp += o.inp;
        self.cw += o.cw;
        self.cr += o.cr;
        self.out += o.out;
        self.rsn += o.rsn;
        if o.inp + o.cr + o.cw > 0 {
            self.cache_missing |= o.cache_missing;
        }
    }

    /// 逐项取较大值（同一条回复的流式重复行，各字段取最大）
    pub fn max(&self, o: &Tok) -> Tok {
        Tok {
            inp: self.inp.max(o.inp),
            cw: self.cw.max(o.cw),
            cr: self.cr.max(o.cr),
            out: self.out.max(o.out),
            rsn: self.rsn.max(o.rsn),
            cache_missing: self.cache_missing | o.cache_missing,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_provenance_survives_aggregation_and_old_books() {
        let older: Tok =
            serde_json::from_str(r#"{"inp":45,"cw":0,"cr":0,"out":15,"rsn":0}"#).unwrap();
        assert_eq!(older.cache_missing, 3);
        let known =
            Tok::from_usage(&serde_json::json!({"input_tokens":120,"cached_input_tokens":0}))
                .unwrap();
        let absent = Tok::from_usage(&serde_json::json!({"input_tokens":120})).unwrap();
        assert_eq!(known.cache_missing, 2);
        assert_eq!(absent.cache_missing, 3);
        let mut aggregate = known;
        aggregate.add(&absent);
        assert_eq!((aggregate.cache_missing, aggregate.total()), (3, 240));
        assert_eq!(
            serde_json::from_str::<Tok>(&serde_json::to_string(&known).unwrap()).unwrap(),
            known
        );
    }
}
