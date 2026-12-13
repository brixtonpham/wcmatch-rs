#![forbid(unsafe_code)]

pub const CASE: u32 = 0x1;
pub const IGNORECASE: u32 = 0x2;
pub const RAWCHARS: u32 = 0x4;
pub const NEGATE: u32 = 0x8;
pub const MINUSNEGATE: u32 = 0x10;
pub const PATHNAME: u32 = 0x20;
pub const DOTMATCH: u32 = 0x40;
pub const EXTMATCH: u32 = 0x80;
pub const GLOBSTAR: u32 = 0x100;
pub const BRACE: u32 = 0x200;
pub const REALPATH: u32 = 0x400;
pub const FOLLOW: u32 = 0x800;
pub const SPLIT: u32 = 0x1000;
pub const MATCHBASE: u32 = 0x2000;
pub const NODIR: u32 = 0x4000;
pub const NEGATEALL: u32 = 0x8000;
pub const FORCEWIN: u32 = 0x10000;
pub const FORCEUNIX: u32 = 0x20000;
pub const GLOBTILDE: u32 = 0x40000;
pub const NOUNIQUE: u32 = 0x80000;
pub const MARK: u32 = 0x1000000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MatchFlags(pub u32);

impl MatchFlags {
    pub const fn new(bits: u32) -> Self {
        Self(bits)
    }

    pub const fn has(self, bit: u32) -> bool {
        (self.0 & bit) != 0
    }

    pub const fn is_pathname(self) -> bool {
        self.has(PATHNAME)
    }

    pub const fn is_dotmatch(self) -> bool {
        self.has(DOTMATCH)
    }

    pub const fn is_extmatch(self) -> bool {
        self.has(EXTMATCH)
    }

    pub const fn is_globstar(self) -> bool {
        self.has(GLOBSTAR)
    }

    pub const fn is_brace(self) -> bool {
        self.has(BRACE)
    }

    pub const fn is_negate(self) -> bool {
        self.has(NEGATE)
    }

    pub const fn is_minusnegate(self) -> bool {
        self.has(MINUSNEGATE)
    }

    pub const fn is_split(self) -> bool {
        self.has(SPLIT)
    }

    pub const fn is_matchbase(self) -> bool {
        self.has(MATCHBASE)
    }

    pub const fn is_negateall(self) -> bool {
        self.has(NEGATEALL)
    }

    pub const fn is_nodir(self) -> bool {
        self.has(NODIR)
    }

    pub const fn is_follow(self) -> bool {
        self.has(FOLLOW)
    }

    pub const fn is_mark(self) -> bool {
        self.has(MARK)
    }

    pub const fn is_realpath(self) -> bool {
        self.has(REALPATH)
    }

    pub const fn is_nounique(self) -> bool {
        self.has(NOUNIQUE)
    }

    pub const fn is_forcewin(self) -> bool {
        self.has(FORCEWIN)
    }

    pub const fn is_forceunix(self) -> bool {
        self.has(FORCEUNIX)
    }

    pub const fn is_case_insensitive(self) -> bool {
        if self.has(CASE) {
            return false;
        }
        if self.has(IGNORECASE) {
            return true;
        }
        if self.has(FORCEUNIX) {
            return false;
        }
        if self.has(FORCEWIN) {
            return true;
        }
        cfg!(target_os = "windows")
    }
}
