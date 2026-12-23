use super::*;

/// The start of a day, a week and a block of 30 days.
const START: i64 = 2100 * 7 * 30 * DAY;

fn candidate(id: i64, taken_at: i64) -> Candidate {
    Candidate {
        id,
        taken_at,
        pinned: false,
    }
}

/// Removes what [`outdated`] says.
fn thin(series: &mut Vec<Candidate>, now: i64) {
    let go = outdated(series, now);
    series.retain(|snapshot| !go.contains(&snapshot.id));
}

/// Which of the snapshots with these ages stay, besides the two newest of the series.
fn staying(ages: &[i64]) -> Vec<i64> {
    // Noon, so that snapshots a few hours apart are of the same day.
    let now = START + 400 * DAY + DAY / 2;
    let mut series: Vec<Candidate> = ages
        .iter()
        .zip(0..)
        .map(|(&age, id)| candidate(id, now - age))
        .chain([candidate(-1, now), candidate(-2, now)])
        .collect();
    thin(&mut series, now);
    series
        .iter()
        .filter(|snapshot| snapshot.id >= 0)
        .map(|snapshot| now - snapshot.taken_at)
        .collect()
}

#[test]
fn the_older_a_snapshot_the_fewer_stay() {
    let hour = 60 * 60;
    let cases: [(&str, &[i64], &[i64]); 6] = [
        ("all of 48 hours", &[0, 1, 2, 2 * DAY], &[0, 1, 2, 2 * DAY]),
        (
            "one per day",
            &[5 * DAY, 5 * DAY + hour, 6 * DAY],
            &[5 * DAY, 6 * DAY],
        ),
        (
            "one per week",
            &[30 * DAY, 31 * DAY, 37 * DAY],
            &[30 * DAY, 37 * DAY],
        ),
        (
            "one per 30 days",
            &[160 * DAY, 170 * DAY, 190 * DAY],
            &[160 * DAY, 170 * DAY],
        ),
        ("12 months", &[360 * DAY], &[360 * DAY]),
        ("nothing older", &[360 * DAY + 1, 5000 * DAY], &[]),
    ];
    for (what, ages, expected) in cases {
        assert_eq!(staying(ages), expected, "{what}");
    }
}

#[test]
fn pinned_ones_and_the_two_newest_always_stay() {
    let mut series: Vec<_> = (0..5).map(|id| candidate(id, START + id * DAY)).collect();
    series[1].pinned = true;
    assert_eq!(outdated(&series, START + 5000 * DAY), [2, 0]);
}

#[test]
fn a_snapshot_from_the_future_makes_no_other_one_go() {
    let now = START + 100 * DAY;
    // In the same block of 30 days, week and day as blocks that the others stand for.
    let past = [
        candidate(1, now - 90 * DAY),
        candidate(2, now - 20 * DAY),
        candidate(3, now - 5 * DAY),
    ];
    for future in [now + 1, now + 10 * DAY, i64::MAX] {
        let mut series = past.to_vec();
        series.push(candidate(4, future));
        assert_eq!(outdated(&series, now), Vec::<i64>::new(), "{future}");
    }
}

#[test]
fn any_time_is_fine() {
    let series = [
        candidate(1, i64::MIN),
        candidate(2, -1),
        candidate(3, 0),
        candidate(4, i64::MAX),
    ];
    for now in [i64::MIN, -1, 0, i64::MAX] {
        outdated(&series, now);
    }
    assert_eq!(outdated(&series, i64::MAX), [2, 1]);
}

/// Times between scans, from several a day to weeks without one, the same in every run.
fn gaps() -> impl Iterator<Item = i64> {
    let mut state = 1_u64;
    std::iter::repeat_with(move || {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        let pick = state >> 33;
        let longest = if pick.is_multiple_of(10) {
            40 * DAY
        } else {
            2 * DAY
        };
        i64::try_from(pick).unwrap() % longest + 1
    })
}

#[test]
fn thinning_out_after_every_scan_leaves_the_same_as_thinning_out_once() {
    let mut all = Vec::new();
    let mut thinned = Vec::new();
    let mut now = START;
    for (id, gap) in (0..1500).zip(gaps()) {
        now += gap;
        all.push(candidate(id, now));
        thinned.push(candidate(id, now));
        thin(&mut thinned, now);
        if id % 100 == 99 {
            let mut once = all.clone();
            thin(&mut once, now);
            assert_eq!(thinned, once, "after {id}");
        }
    }
}

#[test]
fn two_years_of_daily_scans_leave_at_most_45_snapshots() {
    let mut series = Vec::new();
    let mut most = 0;
    for day in 0..730 {
        // Not at the same time every day.
        let now = START + day * DAY + (day * 7919) % DAY;
        series.push(candidate(day, now));
        thin(&mut series, now);
        most = most.max(series.len());
    }
    assert!(most <= 45, "{most}");
    let oldest = series.iter().map(|it| it.taken_at).min().unwrap();
    assert!(oldest < START + 400 * DAY, "a year back is still there");
}

fn weighed(series: i64, id: i64, pinned: bool) -> Weighed {
    Weighed {
        series,
        snapshot: Candidate {
            id,
            taken_at: id,
            pinned,
        },
        entries: 10,
    }
}

#[test]
fn over_the_limit_the_oldest_go_that_may_go() {
    let all = [
        weighed(1, 1, true),
        weighed(1, 2, false),
        weighed(2, 3, false),
        weighed(1, 4, false),
        weighed(2, 5, false),
        weighed(2, 6, false),
        weighed(1, 7, false),
        weighed(1, 8, false),
    ];
    let cases: [(&str, i64, u64, &[i64]); 5] = [
        ("within it", 8, 80, &[]),
        ("one too many", 8, 79, &[2]),
        ("two", 8, 60, &[2, 3]),
        ("not pinned or the two newest of a series", 8, 0, &[2, 3, 4]),
        ("not the saved one", 2, 0, &[3, 4]),
    ];
    for (what, saved, limit, expected) in cases {
        assert_eq!(over_limit(&all, saved, limit), expected, "{what}");
    }
}
