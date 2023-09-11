mod sys;

pub fn sanity_check() -> i32 {
    unsafe { sys::SanityCheck() }
}

#[cfg(test)]
mod test {
    use crate::sanity_check;

    #[test]
    fn ffi_sanity_check() {
        assert_eq!(sanity_check(), 42)
    }
}
