pub const LABEL_COLOR_IDS: [&str; 20] = [
    "crimson",
    "rose",
    "salmon",
    "terracotta",
    "amber",
    "yellow",
    "lime",
    "olive",
    "emerald",
    "mint",
    "teal",
    "cyan",
    "cobalt",
    "navy",
    "periwinkle",
    "indigo",
    "purple",
    "lavender",
    "charcoal",
    "sand",
];

pub fn is_valid_label_color(color: &str) -> bool {
    LABEL_COLOR_IDS.contains(&color)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn label_color_ids_are_twenty_unique_values() {
        let unique: HashSet<_> = LABEL_COLOR_IDS.iter().copied().collect();
        assert_eq!(unique.len(), 20);
        assert!(is_valid_label_color("crimson"));
        assert!(is_valid_label_color("sand"));
        assert!(!is_valid_label_color("invalid"));
    }
}
