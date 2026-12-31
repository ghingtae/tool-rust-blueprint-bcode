include!("extra.inc");

pub fn first<T: Copy>(all: &[T]) -> Option<T> {
    all.first().copied()
}

pub fn low() -> u8 { 1 } pub fn high() -> u8 { 9 }

pub fn unused() -> u8 {
    0
}

#[cfg(test)]
mod tests {
    #[test]
    fn counts() {
        assert_eq!(3, super::one() + super::two());
        assert_eq!(Some(1), super::first(&[1]));
        assert_eq!(Some('a'), super::first(&['a']));
        assert_eq!(10, super::low() + super::high());
    }
}
