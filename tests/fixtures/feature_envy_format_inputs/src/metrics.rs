pub fn small(value: u32) -> u32 { value + 1 }
pub fn medium(value: u32) -> u32 { small(value) * 2 }
pub fn large(value: u32) -> u32 { medium(value) * 3 }
pub fn extra(value: u32) -> u32 { large(value) * 4 }
