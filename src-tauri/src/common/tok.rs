//! token 计数（各平台通用）。inp = 未缓存输入，cw = 缓存写入，cr = 缓存读取，out = 输出（含推理），rsn = 其中推理。

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Tok {
    pub inp: u64,
    pub cw: u64,
    pub cr: u64,
    pub out: u64,
    pub rsn: u64,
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
        }
    }

    pub fn add(&mut self, o: &Tok) {
        self.inp += o.inp;
        self.cw += o.cw;
        self.cr += o.cr;
        self.out += o.out;
        self.rsn += o.rsn;
    }

    /// 逐项取较大值（同一条回复的流式重复行，各字段取最大）
    pub fn max(&self, o: &Tok) -> Tok {
        Tok {
            inp: self.inp.max(o.inp),
            cw: self.cw.max(o.cw),
            cr: self.cr.max(o.cr),
            out: self.out.max(o.out),
            rsn: self.rsn.max(o.rsn),
        }
    }
}
