//! 목록과 일정으로 계획을 만들고, 틀린 것은 까닭을 말하며 멈추는지 본다.

#[cfg(test)]
mod tests {
    use wbs_domain::{Day, Given, GivenRequirement, GivenRisk, GivenTask, Group, Id, Item, Plan, Status, TaskList, Verdict, Words};

    /// 2027-03-10 은 수요일이다.
    fn today() -> Day {
        Day::parse("2027-03-10").unwrap()
    }

    fn on(days: i32) -> Option<String> {
        Some(today().plus(days).to_string())
    }

    /// `x T1 쿠폰 계산. 끝: 가` 꼴의 줄들.
    fn list(lines: &[&str]) -> TaskList {
        let tasks = lines.iter().map(|line| {
            let (mark, rest) = line.split_once(' ').unwrap();
            let (id, text) = rest.split_once(' ').unwrap();
            let mut words = Words::default();
            words.push(text);
            Item {
                id: Id::parse(id).unwrap(),
                done: mark == "x",
                words,
                code: Vec::new(),
            }
        });
        TaskList {
            title: "쿠폰".to_owned(),
            groups: vec![Group {
                name: "규칙".to_owned(),
                tasks: tasks.collect(),
            }],
            ..TaskList::default()
        }
    }

    fn usual() -> TaskList {
        list(&["x T1 계산. 끝: 테스트", "- T2 API. 선행 T1, X1", "- X1 문구(기획)"])
    }

    fn dates(start: i32, end: i32) -> GivenTask {
        GivenTask {
            start: on(start),
            end: on(end),
            ..GivenTask::default()
        }
    }

    /// 쉬는 날이 없는 일정. T1 은 이틀 늦게 끝났고 T2 는 하루 늦었다.
    fn schedule() -> Given {
        Given {
            weekdays: Some(Vec::new()),
            tasks: vec![
                (
                    "T1".to_owned(),
                    GivenTask {
                        done: on(-3),
                        days: Some(1.0),
                        ..dates(-6, -5)
                    },
                ),
                (
                    "T2".to_owned(),
                    GivenTask {
                        days: Some(3.0),
                        ..dates(-2, -1)
                    },
                ),
                ("X1".to_owned(), dates(-6, -2)),
            ],
            ..Given::default()
        }
    }

    fn with(name: &str, change: impl FnOnce(&mut GivenTask)) -> Given {
        let mut given = schedule();
        change(&mut given.tasks.iter_mut().find(|(id, _)| id == name).unwrap().1);
        given
    }

    fn plan(list: TaskList, given: Given) -> Plan {
        Plan::new(list, given, today()).unwrap()
    }

    fn shares(plan: &Plan) -> Vec<Option<f64>> {
        plan.tasks().map(|task| task.share).collect()
    }

    #[test]
    fn the_plan_and_the_progress_are_counted() {
        let plan = plan(usual(), schedule());
        assert_eq!([Some(25.0), Some(75.0), None], shares(&plan)[..]);
        assert_eq!(
            [Some(2), Some(1), Some(2)],
            plan.tasks().map(|task| task.late(today())).collect::<Vec<_>>()[..]
        );
        let progress = plan.progress();
        assert_eq!(
            (1.0, 0.25, 3, Verdict::Behind(75.0)),
            (progress.planned, progress.actual, progress.late, progress.verdict)
        );
        assert_eq!((0.0, 0.25), (plan.planned(today().plus(-6)), plan.planned(today().plus(-5))));
        assert_eq!((0.0, 0.25), (plan.actual(today().plus(-4)), plan.actual(today().plus(-3))));
        assert_eq!(
            [Status::Done, Status::Waiting, Status::Waiting],
            plan.tasks().map(|task| task.status).collect::<Vec<_>>()[..]
        );
        let line = plan.timeline.unwrap();
        assert_eq!((1, today().plus(-6), today().plus(14)), (line.step, line.first, line.last));
    }

    #[test]
    fn a_plan_of_the_days_to_come_starts_on_its_first_day() {
        let given = Given {
            weekdays: Some(Vec::new()),
            tasks: vec![("T1".to_owned(), dates(5, 6))],
            ..Given::default()
        };
        let line = plan(list(&["- T1 계산"]), given).timeline.unwrap();
        assert_eq!((today().plus(5), today().plus(20)), (line.first, line.last));
    }

    #[test]
    fn a_long_plan_has_one_step_a_week() {
        let long = |days: i32| plan(usual(), with("T2", |task| task.end = on(days))).timeline.unwrap();
        // 첫날은 엿새 전이다. 92일부터 한 주씩 센다.
        assert_eq!((1, 7), (long(84).step, long(85).step));
        let weeks = long(200);
        assert!(weeks.steps.iter().all(|day| day.weekday() == 0));
        assert!(weeks.first <= today().plus(-6));
        assert!(weeks.last >= today().plus(228));
    }

    #[test]
    fn the_verdict_is_about_what_is_left() {
        let waiting = plan(list(&["x T1 계산", "x T2 API", "- X1 문구"]), with("T2", |task| task.done = on(-1)));
        assert_eq!(Verdict::OnlyWaits, waiting.progress().verdict);
        let mut given = with("T2", |task| task.done = on(-1));
        given.tasks[2].1.done = on(0);
        let ended = plan(list(&["x T1 계산", "x T2 API", "x X1 문구"]), given);
        assert_eq!(Verdict::AllDone, ended.progress().verdict);
        // 모두 끝났으면 뒤에 칸을 더 두지 않는다.
        assert_eq!(today(), ended.timeline.unwrap().last);
        let mut given = with("T1", |task| task.days = Some(1000.0));
        given.tasks[1].1.days = Some(0.01);
        let tiny = plan(usual(), given);
        assert_eq!((1.0, Verdict::OnTrack), (tiny.progress().actual, tiny.progress().verdict));
    }

    #[test]
    fn an_effort_that_nobody_gave_is_not_made_up() {
        let none = plan(usual(), Given::default());
        assert_eq!((false, None), (none.effort, none.timeline.clone()));
        assert_eq!([Some(50.0), Some(50.0), None], shares(&none)[..]);
        let one = GivenTask {
            days: Some(4.0),
            ..GivenTask::default()
        };
        let some = plan(
            usual(),
            Given {
                tasks: vec![("T1".to_owned(), one)],
                ..Given::default()
            },
        );
        assert!(some.effort);
        assert_eq!([Some(100.0), Some(0.0), None], shares(&some)[..]);
        assert_eq!([Some(4.0), None, None], some.tasks().map(|task| task.days).collect::<Vec<_>>()[..]);
        // 날짜가 있으면 쉬는 날을 뺀 날수다. 금요일부터 월요일까지는 이틀이다.
        let days = plan(
            list(&["- T1 계산"]),
            Given {
                tasks: vec![("T1".to_owned(), dates(2, 5))],
                ..Given::default()
            },
        );
        assert_eq!([Some(2.0)], days.tasks().map(|task| task.days).collect::<Vec<_>>()[..]);
    }

    #[test]
    fn a_requirement_is_the_same_on_both_sides() {
        let asked = |requirement: &str, given: Vec<GivenRequirement>| {
            let task = GivenTask {
                requirement: requirement.to_owned(),
                ..GivenTask::default()
            };
            let made = plan(
                usual(),
                Given {
                    tasks: vec![("T1".to_owned(), task)],
                    requirements: given,
                    ..Given::default()
                },
            );
            let of_task = made.tasks().next().unwrap().requirement.clone();
            let rows = made
                .requirements
                .iter()
                .map(|one| (one.item.clone(), one.tasks.iter().map(Id::to_string).collect::<Vec<_>>().join(" ")));
            (of_task, rows.collect::<Vec<_>>())
        };
        let item = |name: &str, tasks: &[&str]| GivenRequirement {
            item: name.to_owned(),
            tasks: tasks.iter().map(|&one| one.to_owned()).collect(),
            ..GivenRequirement::default()
        };
        let rows = |rows: &[(&str, &str)]| rows.iter().map(|(a, b)| ((*a).to_owned(), (*b).to_owned())).collect::<Vec<_>>();
        for (requirement, given, of_task, shown) in [
            (
                "PAY-01, PAY-02",
                vec![item("PAY-01", &[])],
                "PAY-01, PAY-02",
                rows(&[("PAY-01", "T1"), ("PAY-02", "T1")]),
            ),
            (
                "PAY-01 PAY-02",
                vec![],
                "PAY-01 PAY-02",
                rows(&[("PAY-01", "T1"), ("PAY-02", "T1")]),
            ),
            ("", vec![item(" PAY-01 ", &["T1", "T1"])], "PAY-01", rows(&[("PAY-01", "T1")])),
            (
                "로그인 정책",
                vec![item("로그인", &[])],
                "로그인 정책",
                rows(&[("로그인", ""), ("로그인 정책", "T1")]),
            ),
            ("가, 나", vec![item("가, 나", &["T2"])], "가, 나", rows(&[("가, 나", "T2 T1")])),
            (
                "PAY-01",
                vec![item("B-1", &["T1"])],
                "PAY-01, B-1",
                rows(&[("B-1", "T1"), ("PAY-01", "T1")]),
            ),
        ] {
            assert_eq!((of_task.to_owned(), shown), asked(requirement, given), "{requirement}");
        }
    }

    #[test]
    fn a_schedule_that_does_not_fit_is_refused() {
        let with_more = |more: Given| Given {
            requirements: more.requirements,
            risks: more.risks,
            milestones: more.milestones,
            ..schedule()
        };
        let mut without = schedule();
        without.tasks.remove(1);
        let mut unknown = schedule();
        unknown.tasks.push(("T9".to_owned(), GivenTask::default()));
        let text = |text: &str| Some(text.to_owned());
        for (why, given) in [
            ("일정의 T9 가 할 일 목록에 없다", unknown),
            ("T2 에 날짜가 없다", without),
            ("T2 를 날짜로 읽지 못했다", with("T2", |task| task.end = text("내일"))),
            ("T2 에는 시작(start)과 끝(end)을 함께", with("T2", |task| task.end = None)),
            ("T2 가 시작하기 전에 끝난다", with("T2", |task| task.end = on(-9))),
            (
                "T2 의 2027-03-09(화)은 쉬는 날",
                Given {
                    dates: vec![on(-1).unwrap()],
                    ..schedule()
                },
            ),
            ("T1 는 끝난 작업이다", with("T1", |task| task.done = None)),
            ("끝나지 않았다", with("T2", |task| task.done = on(-1))),
            ("오늘보다 뒤", with("T1", |task| task.done = on(1))),
            ("선행 T1 이 끝나기 전(2027-03-05)", with("T2", |task| task.start = on(-6))),
            ("0보다 크고", with("T2", |task| task.days = Some(0.0))),
            ("10,000보다 작은 수", with("T2", |task| task.days = Some(10_000.0))),
            ("X1 는 기다리는 일이라 공수", with("X1", |task| task.days = Some(1.0))),
            ("상태 '완료'", with("T2", |task| task.status = text("완료"))),
            ("상태 '거의 끝'", with("T2", |task| task.status = text("거의 끝"))),
            ("T2 의 impact 와 response", with("T2", |task| task.impact = "T1".to_owned())),
            ("X1 의 영향 작업(impact) T9", with("X1", |task| task.impact = "결제, T9".to_owned())),
            ("X1 의 영향 작업(impact) T9", with("X1", |task| task.impact = "T9(구현)".to_owned())),
            ("X1 의 영향 작업(impact) T9", with("X1", |task| task.impact = "T1/T9".to_owned())),
            (
                "요구사항 'PAY-01' 이 두 번 나온다",
                with_more(Given {
                    requirements: ["PAY-01", " PAY-01"]
                        .map(|item| GivenRequirement {
                            item: item.to_owned(),
                            ..GivenRequirement::default()
                        })
                        .into(),
                    ..Given::default()
                }),
            ),
            (
                "위험 R1 의 영향 작업(impact) T9",
                with_more(Given {
                    risks: vec![GivenRisk {
                        id: "R1".to_owned(),
                        impact: "T9".to_owned(),
                        ..GivenRisk::default()
                    }],
                    ..Given::default()
                }),
            ),
            (
                "이름(item)이 없다",
                with_more(Given {
                    requirements: vec![GivenRequirement::default()],
                    ..Given::default()
                }),
            ),
            (
                "대응하는 T9",
                with_more(Given {
                    requirements: vec![GivenRequirement {
                        item: "가".to_owned(),
                        tasks: vec!["T9".to_owned()],
                        ..GivenRequirement::default()
                    }],
                    ..Given::default()
                }),
            ),
            (
                "2027-01-04 이 두 번",
                with_more(Given {
                    milestones: vec![("2027-01-04".to_owned(), "가".to_owned()), ("2027-1-4".to_owned(), "나".to_owned())],
                    ..Given::default()
                }),
            ),
            (
                "milestones 를 적으려면",
                Given {
                    milestones: vec![(on(1).unwrap(), "출시".to_owned())],
                    ..Given::default()
                },
            ),
            (
                "완료일(done)이나",
                Given {
                    tasks: vec![(
                        "T1".to_owned(),
                        GivenTask {
                            done: on(-1),
                            ..GivenTask::default()
                        },
                    )],
                    ..Given::default()
                },
            ),
            ("일정이 너무 길다", with("T2", |task| task.end = text("2100-12-31"))),
        ] {
            let refused = Plan::new(usual(), given, today()).unwrap_err();
            assert!(refused.0.contains(why), "{why}: {refused}");
        }
    }

    #[test]
    fn a_wait_without_a_date_does_not_hide_what_is_before_it() {
        let mut given = with("T2", |task| task.start = on(-6));
        given.tasks.pop();
        let through = list(&["x T1 계산", "- T2 API. 선행 X1", "- X1 문구. 선행 T1"]);
        assert!(Plan::new(through, given, today()).unwrap_err().0.contains("선행 T1 이 끝나기 전"));
    }

    #[test]
    fn a_finished_task_may_keep_the_state_it_had() {
        let kept = plan(usual(), with("T1", |task| task.status = Some("진행".to_owned())));
        assert_eq!(Some(Status::Done), kept.tasks().next().map(|task| task.status));
    }

    /// 예정일이 오늘인 작업은 아직 늦지 않았다.
    #[test]
    fn a_task_due_today_is_not_late_yet() {
        let mut given = schedule();
        for (name, task) in &mut given.tasks {
            if name == "T2" {
                task.end = on(0);
            }
        }
        let plan = Plan::new(usual(), given, today()).unwrap();
        let late: Vec<_> = plan.tasks().map(|task| task.late(today())).collect();
        assert_eq!(vec![Some(2), None, Some(2)], late);
        assert_eq!(2, plan.progress().late);
    }
}
