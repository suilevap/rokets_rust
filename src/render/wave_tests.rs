use super::*;

#[test]
fn chains_and_loops_have_sealed_or_matching_ports() {
    for n in 1..=7 {
        for mask in 0..(1 << n) {
            let bends: Vec<_> = (0..n).map(|i| mask & (1 << i) != 0).collect();
            for closed in [true, false] {
                for seed in [0, 7, 85, 40519, u32::MAX] {
                    let parts = collapse(&bends, closed, seed);
                    assert_eq!(parts.len(), n);
                    if closed {
                        assert_eq!(parts[n - 1].outlet, parts[0].inlet);
                    } else {
                        assert_eq!(parts[0].inlet, Closed);
                        assert_eq!(parts[n - 1].outlet, Closed);
                    }
                    for (i, part) in parts.iter().enumerate() {
                        if bends[i] {
                            assert_eq!(part.inlet, part.outlet);
                        }
                        if i > 0 {
                            assert_eq!(parts[i - 1].outlet, part.inlet);
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn local_seed_is_repeatable_and_all_transitions_can_appear() {
    let bays = [false; 64];
    let first = collapse(&bays, true, 731);
    assert_eq!(first, collapse(&bays, true, 731));
    assert_ne!(first, collapse(&bays, true, 732));
    let mut seen = Vec::new();
    for seed in 1..16 {
        seen.extend(collapse(&bays, true, seed));
    }
    for part in PARTS {
        assert!(seen.contains(&part));
    }
}
