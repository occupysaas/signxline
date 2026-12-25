//! The render worker's child, its protocol and the conversions it shares
//! with the in-process test renderer (Plan 1.4b Task 7; spec §8.1, §10).
//!
//! The tests of the child run the real binary (Linux only, spec §14); the
//! others call `convert` in process.

#[path = "../../../crates/signxline-api/tests/common/pdf.rs"]
mod pdf;

use std::process::Command;

use signxline::render::convert;
use signxline_api::render::{Call, Reply};
use signxline_core::page_image::{ImageRule, plan};

fn rule(dpi: Option<u32>, max_width: Option<u32>, max_height: Option<u32>) -> ImageRule {
    ImageRule {
        dpi,
        max_width,
        max_height,
        list_caps: false,
    }
}

/// The rules of `crates/signxline-core/tests/page_image.rs`.
fn rules() -> Vec<ImageRule> {
    vec![
        ImageRule::default(),
        rule(Some(1), None, None),
        rule(Some(310), None, None),
        rule(None, Some(480), None),
        rule(None, Some(960), None),
        rule(None, Some(1600), None),
        rule(None, Some(500), None),
        rule(None, None, Some(500)),
        ImageRule {
            dpi: Some(310),
            list_caps: true,
            ..ImageRule::default()
        },
        rule(Some(94), Some(480), None),
    ]
}

/// About 200 page sizes, from 1 to 14,400 points, that cover the rounding
/// edges. Most are small, so that each render stays quick.
fn sizes() -> Vec<(f64, f64)> {
    let mut sizes = vec![
        (612.0, 792.0),
        (792.0, 612.0),
        (595.28, 841.89),
        (1.0, 1.0),
        (1.0, 14_400.0),
        (14_400.0, 1.0),
        (14_400.0, 14_400.0),
        (3000.0, 4000.0),
        (8192.0, 100.0),
        (36.0, 108.0),
        (180.0, 612.0),
        (612.0, 100.0),
    ];
    // Sides whose `side × 94 / 72` falls on .5.
    for k in 0..60 {
        let side = 18.0 * f64::from(2 * k + 1) / 47.0;
        sizes.push((side, 400.0 - side));
    }
    // Sides whose `side / 72` falls on .5 (dpi 1).
    for k in 0..12 {
        let side = 36.0 * f64::from(2 * k + 1);
        sizes.push((side, side / 2.0 + 0.5));
    }
    // Heights whose `height × 500 / 612` falls on .5 (`max_width` 500).
    for k in 0..60 {
        sizes.push((612.0, 1.224 * (f64::from(k) * 7.0 + 0.5)));
    }
    // A spread of other shapes.
    for k in 1..=60 {
        sizes.push((f64::from(k) * 13.37, 1000.0 / f64::from(k) + 1.0));
    }
    sizes
}

#[test]
fn plan_matches_library_size() {
    let rules = rules();
    let sizes = sizes();
    assert!(sizes.len() >= 200, "{}", sizes.len());
    for (width, height) in sizes {
        let file = pdf::pdf(&[pdf::Page::empty([0.0, 0.0, width, height])]);
        let mut doc = convert::open(file).unwrap_or_else(|e| panic!("{width} x {height}: {e:?}"));
        // The page as the library reads it: its sides pass through `f32`.
        let page = match convert::run_call(&mut doc, &Call::Open) {
            Ok(Reply::Pages(pages)) => pages[0],
            other => panic!("{width} x {height}: {other:?}"),
        };
        for rule in &rules {
            let planned = plan(&page, rule);
            let call = Call::Render {
                page: 1,
                rule: *rule,
            };
            match convert::run_call(&mut doc, &call) {
                Ok(Reply::Image { width, height, .. }) => assert_eq!(
                    (width, height),
                    (planned.width, planned.height),
                    "{page:?} {rule:?} {planned:?}"
                ),
                other => panic!("{page:?} {rule:?} {planned:?}: {other:?}"),
            }
        }
    }
}

#[test]
fn run_length_image_renders() {
    assert_eq!(
        pdf::run_length(7, 300),
        vec![0x81, 7, 0x81, 7, 213, 7, 0x80]
    );
    assert_eq!(pdf::run_length(7, 129), vec![0x81, 7, 0, 7, 0x80]);
    // 96,000,000 bytes take 750,000 pairs.
    assert_eq!(pdf::run_length(9, 96_000_000).len(), 1_500_001);

    let image = pdf::gray_run_length_image(64, 64, 0x80);
    let page = pdf::Page::empty([0.0, 0.0, 64.0, 64.0]).draw(
        "Im1",
        image,
        [64.0, 0.0, 0.0, 64.0, 0.0, 0.0],
    );
    let mut doc = convert::open(pdf::pdf(&[page])).expect("the document opens");
    let call = Call::Render {
        page: 1,
        rule: rule(Some(72), None, None),
    };
    let png = match convert::run_call(&mut doc, &call) {
        Ok(Reply::Image {
            width, height, png, ..
        }) => {
            assert_eq!((width, height), (64, 64));
            png
        }
        other => panic!("{other:?}"),
    };
    let decoder = png::Decoder::new(std::io::Cursor::new(&png[..]));
    let mut reader = decoder.read_info().expect("a PNG");
    let mut rgb = vec![0; reader.output_buffer_size().expect("a size")];
    let info = reader.next_frame(&mut rgb).expect("the pixels");
    assert_eq!(
        (info.color_type, info.bit_depth),
        (png::ColorType::Rgb, png::BitDepth::Eight)
    );
    assert_eq!((info.width, info.height), (64, 64));
    for y in [8usize, 32, 56] {
        for x in [8usize, 32, 56] {
            let at = (y * 64 + x) * 3;
            for channel in &rgb[at..at + 3] {
                assert!(channel.abs_diff(0x80) <= 3, "({x}, {y}): {channel}");
            }
        }
    }
}

/// The variable that makes [`panic_helper`] panic.
const PANIC_HELPER: &str = "SIGNXLINE_TEST_PANIC_HELPER";

/// Installs the child's panic hook and panics; run only by
/// [`panic_hook_prints_nothing`].
#[test]
#[ignore = "run by panic_hook_prints_nothing, with its variable set"]
fn panic_helper() {
    if std::env::var_os(PANIC_HELPER).is_none() {
        return;
    }
    signxline::render::child::quiet_panic_hook();
    panic!("MARKER-PANIC");
}

#[test]
fn panic_hook_prints_nothing() {
    let exe = std::env::current_exe().expect("the test binary");
    let output = Command::new(exe)
        .args([
            "panic_helper",
            "--exact",
            "--ignored",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(PANIC_HELPER, "1")
        .output()
        .expect("run the helper");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    // The helper ran, and failed by its panic.
    assert!(!output.status.success(), "{stdout}");
    assert!(stdout.contains("panic_helper"), "{stdout}");
    assert!(!stderr.contains("MARKER-PANIC"), "{stderr}");
    assert!(!stdout.contains("MARKER-PANIC"), "{stdout}");
}

#[cfg(target_os = "linux")]
mod child {
    use std::io::Read;
    use std::process::{Child, Command, Stdio};
    use std::time::{Duration, Instant};

    use signxline::render::child::EXIT_ORPHANED;
    use signxline::render::protocol::{
        Decoder, FIELDS_CAP, Frame, FrameError, IMAGE_CAP, JSON_CAP, Next, PNG_SIGNATURE,
        TAG_BYTES, TAG_JSON, WireRequest, png_size, read_frame_sync, rewrite_cap, write_frame,
    };
    use signxline_api::render::{Call, PdfFailure, RenderOutput, Reply};
    use signxline_core::page_image::ImageRule;
    use signxline_core::tabs::anchor::AnchorQueryKey;
    use signxline_core::tabs::transform::FieldRecordKind;

    use super::pdf;

    const EXE: &str = env!("CARGO_BIN_EXE_signxline");

    /// `api.document_max_bytes` by default.
    const DOCUMENT_MAX: u64 = 26_214_400;

    const FORM_FIELDS: Call = Call::FormFields {
        max_fields: 10_001,
        max_reply_bytes: 8 << 20,
    };

    /// Starts the worker with this parent ID, as the pool does: an empty
    /// environment, the working directory `/`, stderr to `/dev/null`.
    fn start(parent: u32) -> Child {
        Command::new(EXE)
            .args([
                "render-worker",
                "--parent",
                &parent.to_string(),
                "--memory-mib",
                "2048",
                "--cpu-secs",
                "120",
            ])
            .env_clear()
            .current_dir("/")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("start the worker")
    }

    /// Writes the request and closes stdin.
    fn send(child: &mut Child, calls: &[Call], document: &[u8]) {
        let mut stdin = child.stdin.take().expect("stdin");
        let request = serde_json::to_vec(&WireRequest::new(calls)).expect("the request");
        write_frame(&mut stdin, TAG_JSON, &request).expect("write the request");
        write_frame(&mut stdin, TAG_BYTES, document).expect("write the document");
    }

    fn cap(next: Next) -> u64 {
        match next {
            Next::FieldsJson => FIELDS_CAP,
            Next::Rewritten => rewrite_cap(DOCUMENT_MAX),
            Next::Image => IMAGE_CAP,
            Next::Json | Next::Nothing => JSON_CAP,
        }
    }

    /// Runs one request through the binary, with this test as its parent:
    /// the frames it wrote and what they decode to. It must end with
    /// `done`, write nothing after it and exit 0.
    fn exchange(calls: &[Call], document: &[u8]) -> (Vec<Frame>, RenderOutput) {
        let mut child = start(std::process::id());
        send(&mut child, calls, document);
        let mut stdout = child.stdout.take().expect("stdout");
        let mut decoder = Decoder::new(calls);
        let mut frames = Vec::new();
        while !decoder.is_done() {
            let frame = read_frame_sync(&mut stdout, cap(decoder.expects())).expect("a frame");
            frames.push(frame.clone());
            decoder.push(frame).expect("a reply that fits the calls");
        }
        assert!(matches!(
            read_frame_sync(&mut stdout, JSON_CAP),
            Err(FrameError::Closed)
        ));
        let status = child.wait().expect("the exit");
        assert!(status.success(), "{status:?}");
        (frames, decoder.finish().expect("done"))
    }

    fn query(text: &str) -> AnchorQueryKey {
        AnchorQueryKey {
            text: text.to_owned(),
            case_sensitive: false,
            whole_word: false,
            allow_white_space: true,
        }
    }

    /// Letter, then Letter turned by 90 degrees; `/sn1/` on each.
    fn two_pages() -> Vec<u8> {
        pdf::pdf(&[
            pdf::Page::default().text(72.0, 600.0, 12.0, "/sn1/"),
            pdf::Page::default()
                .text(72.0, 600.0, 12.0, "/sn1/")
                .rotate(90),
        ])
    }

    /// Four fields with five widgets.
    fn form() -> Vec<u8> {
        pdf::Doc::new(vec![pdf::Page::default()])
            .field(pdf::text_field(
                "name",
                1,
                [72.0, 600.0, 272.0, 620.0],
                Some("Ada"),
            ))
            .field(pdf::check_box("agree", 1, [72.0, 560.0, 86.0, 574.0], true))
            .field(pdf::radio_group(
                "pick",
                &[
                    (1, [72.0, 520.0, 86.0, 534.0], "a"),
                    (1, [100.0, 520.0, 114.0, 534.0], "b"),
                ],
                Some("b"),
            ))
            .field(pdf::choice_field(
                "color",
                1,
                [72.0, 480.0, 172.0, 500.0],
                &[("r", "Red"), ("g", "Green")],
                Some("g"),
                true,
            ))
            .build()
    }

    fn bytes_frames(frames: &[Frame]) -> Vec<&Frame> {
        frames
            .iter()
            .filter(|frame| matches!(frame, Frame::Bytes(_)))
            .collect()
    }

    #[test]
    fn signature_limits() {
        for (w, h, accepted) in [(1600, 600, true), (1601, 1, false), (1, 601, false)] {
            let mut bytes = Vec::new();
            png::Encoder::new(&mut bytes, w, h)
                .write_header()
                .unwrap()
                .write_image_data(&vec![42; (w * h) as usize])
                .unwrap();
            let (_, out) = exchange(&[Call::Signature], &bytes);
            assert_eq!(
                matches!(out.replies.as_slice(), [Reply::Rewritten(_)]),
                accepted
            );
            assert_eq!(out.error.is_none(), accepted);
        }
    }

    #[test]
    fn page_text_round_trip() {
        let words = pdf::Page::default().text(125., 720., 12., "world");
        let (_, words) = exchange(&[Call::Text], &pdf::pdf(&[words.clone(), words.rotate(90)]));
        let [Reply::Text(lines)] = words.replies.as_slice() else {
            panic!()
        };
        assert_eq!(lines, &["Hello world", "Hello world"]);
        let (_, output) = exchange(&[Call::Text], &two_pages());
        let [Reply::Text(text)] = output.replies.as_slice() else {
            panic!()
        };
        assert_eq!(text, &["Hello\n/sn1/", "Hello\n/sn1/"]);
        assert!(!format!("{output:?}").contains("/sn1/"));
    }

    #[test]
    fn round_trip_each_call() {
        let calls = vec![
            Call::Open,
            Call::HasSignatures,
            Call::RemoveFormFields,
            Call::FindAnchors {
                queries: vec![query("/sn1/")],
                max_per_query: 1001,
                max_total: 10_001,
            },
            Call::StampCheck {
                text: "Envelope ID 1234".to_owned(),
            },
            Call::Render {
                page: 1,
                rule: ImageRule {
                    max_width: Some(480),
                    ..ImageRule::default()
                },
            },
        ];
        let (frames, output) = exchange(&calls, &two_pages());
        assert_eq!(output.error, None);
        let [pages, signed, unchanged, matches, stamped, image] = &output.replies[..] else {
            panic!("{output:?}");
        };

        let Reply::Pages(pages) = pages else {
            panic!("{pages:?}");
        };
        let pages: Vec<(u32, f64, f64, u16)> = pages
            .iter()
            .map(|p| (p.number, p.width, p.height, p.rotation))
            .collect();
        assert_eq!(pages, vec![(1, 612.0, 792.0, 0), (2, 792.0, 612.0, 90)]);

        assert_eq!(signed, &Reply::Signed(false));

        // No form: `{"ok": "unchanged"}` and no `B` frame.
        assert_eq!(unchanged, &Reply::Unchanged);
        let unchanged_json: serde_json::Value =
            serde_json::from_slice(frames[2].body()).expect("JSON");
        assert_eq!(unchanged_json, serde_json::json!({"ok": "unchanged"}));

        let Reply::Matches(lists) = matches else {
            panic!("{matches:?}");
        };
        assert_eq!(lists.len(), 1);
        let on: Vec<u32> = lists[0].iter().map(|m| m.page).collect();
        assert_eq!(on, vec![1, 2]);

        assert_eq!(stamped, &Reply::Stamped);

        let Reply::Image {
            page,
            width,
            height,
            png,
        } = image
        else {
            panic!("{image:?}");
        };
        assert_eq!((*page, *width, *height), (1, 480, 621));
        assert!(png.starts_with(&PNG_SIGNATURE));
        assert_eq!(png_size(png), Some((480, 621)));

        // The PNG is the one `B` frame.
        let bytes = bytes_frames(&frames);
        assert_eq!(bytes.len(), 1);
        assert_eq!(bytes[0].body(), &png[..]);
    }

    #[test]
    fn form_fields_and_their_removal() {
        let calls = vec![FORM_FIELDS, Call::RemoveFormFields, FORM_FIELDS];
        let (frames, output) = exchange(&calls, &form());
        assert_eq!(output.error, None);
        let [before, rewritten, after] = &output.replies[..] else {
            panic!("{output:?}");
        };

        // One record per widget: the radio group has two.
        let Reply::Fields(fields) = before else {
            panic!("{before:?}");
        };
        assert_eq!(fields.len(), 5);
        let radios = fields
            .iter()
            .filter(|f| matches!(f.kind, FieldRecordKind::Radio { .. }))
            .count();
        assert_eq!(radios, 2);
        assert!(fields.iter().all(|f| f.page == 1));

        // A `B` frame with the new document, which the same request then
        // reads as without fields.
        let Reply::Rewritten(document) = rewritten else {
            panic!("{rewritten:?}");
        };
        assert!(document.starts_with(b"%PDF-"));
        let bytes = bytes_frames(&frames);
        assert_eq!(bytes.len(), 1);
        assert_eq!(bytes[0].body(), &document[..]);
        assert_eq!(after, &Reply::Fields(Vec::new()));
    }

    #[test]
    fn errors_stop_the_calls() {
        let calls = vec![
            Call::Render {
                page: 3,
                rule: ImageRule::default(),
            },
            Call::Open,
        ];
        let (frames, output) = exchange(&calls, &two_pages());
        assert!(output.replies.is_empty(), "{output:?}");
        assert_eq!(
            output.error,
            Some((0, PdfFailure::PageOutOfRange { page: 3, pages: 2 }))
        );
        // The error and `done`: no reply for `open`.
        assert_eq!(frames.len(), 2);
    }

    #[test]
    fn too_many_matches() {
        // 1002 `x`, 40 to a line.
        let mut page = pdf::Page::empty(pdf::LETTER);
        let mut left = 1002;
        let mut y = 760.0;
        while left > 0 {
            let count = left.min(40);
            page = page.text(36.0, y, 6.0, &vec!["x"; count].join(" "));
            left -= count;
            y -= 8.0;
        }
        let document = pdf::pdf(&[page]);
        let find = |max_per_query| Call::FindAnchors {
            queries: vec![query("x")],
            max_per_query,
            max_total: 10_001,
        };

        let calls = vec![find(1001)];
        let (_, output) = exchange(&calls, &document);
        assert_eq!(output.error, Some((0, PdfFailure::TooManyMatches)));
        assert!(output.replies.is_empty());

        // At the cap, the list is answered.
        let calls = vec![find(1002)];
        let (_, output) = exchange(&calls, &document);
        assert_eq!(output.error, None);
        let [Reply::Matches(lists)] = &output.replies[..] else {
            panic!("{output:?}");
        };
        assert_eq!(lists[0].len(), 1002);
    }

    fn many_fields(count: usize, value: Option<&str>) -> Vec<u8> {
        let mut doc = pdf::Doc::new(vec![pdf::Page::default()]);
        for i in 0..count {
            let x = 10.0 + (i % 50) as f64 * 11.0;
            let y = 10.0 + (i / 50 % 70) as f64 * 11.0;
            doc.fields.push(pdf::text_field(
                &format!("f{i}"),
                1,
                [x, y, x + 10.0, y + 10.0],
                value,
            ));
        }
        doc.build()
    }

    #[test]
    fn too_many_fields() {
        let calls = vec![FORM_FIELDS];

        // 10,002 widgets.
        let (_, output) = exchange(&calls, &many_fields(10_002, None));
        assert_eq!(output.error, Some((0, PdfFailure::TooManyFields)));
        assert!(output.replies.is_empty());

        // 2,000 widgets whose values are 4,400 bytes each: 8,800,000 bytes
        // of text, under the library's 16 MiB, over `max_reply_bytes`.
        let value = "v".repeat(4400);
        let (_, output) = exchange(&calls, &many_fields(2000, Some(&value)));
        assert_eq!(output.error, Some((0, PdfFailure::TooManyFields)));
        assert!(output.replies.is_empty());
    }

    #[test]
    fn open_of_80000_pages_is_too_large() {
        // About 80 bytes of JSON a page, 6.4 MB in all.
        let document = pdf::empty_pages(80_000, pdf::A4);
        let calls = [Call::Open];
        let mut child = start(std::process::id());
        send(&mut child, &calls, &document);
        let mut stdout = child.stdout.take().expect("stdout");
        let read = read_frame_sync(&mut stdout, JSON_CAP);
        let _ = child.kill();
        let _ = child.wait();
        match read {
            Err(FrameError::OverCap { len }) => assert!(len > JSON_CAP, "{len}"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn orphan_child_exits_at_once() {
        // A process the test started and reaped: never this test's own,
        // so `getppid()` cannot match it, also as PID 1 in a container.
        let mut gone = Command::new("/bin/true").spawn().expect("start /bin/true");
        let pid = gone.id();
        gone.wait().expect("reap /bin/true");

        // Stdin stays open: the child exits before it reads anything.
        let mut child = start(pid);
        let started = Instant::now();
        let status = loop {
            if let Some(status) = child.try_wait().expect("the child's state") {
                break status;
            }
            // Only there to end a test that hangs.
            if started.elapsed() > Duration::from_secs(300) {
                let _ = child.kill();
                let _ = child.wait();
                panic!("the orphaned child did not exit");
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        assert_eq!(status.code(), Some(i32::from(EXIT_ORPHANED)));
        let mut out = Vec::new();
        child
            .stdout
            .take()
            .expect("stdout")
            .read_to_end(&mut out)
            .expect("read stdout");
        assert!(out.is_empty(), "{} bytes on stdout", out.len());
        drop(child.stdin.take());
    }

    /// A line of `/proc/<pid>/<file>` that starts with `name`.
    fn proc_line(pid: u32, file: &str, name: &str) -> String {
        let text = std::fs::read_to_string(format!("/proc/{pid}/{file}")).unwrap_or_default();
        text.lines()
            .find(|line| line.starts_with(name))
            .unwrap_or_default()
            .to_owned()
    }

    /// Waits until the child has set its last limit, so all its guards.
    fn wait_for_setup(child: &Child) {
        let started = Instant::now();
        while !proc_line(child.id(), "limits", "Max core file size").contains(" 0  ") {
            assert!(started.elapsed() < Duration::from_secs(300), "no setup");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Stopping the server signals its children too (Ctrl-C, systemd): the
    /// request in flight goes on, and the parent decides when it ends.
    #[test]
    fn stop_signals_do_not_end_the_child() {
        let mut child = start(std::process::id());
        wait_for_setup(&child);
        for signal in ["-TERM", "-INT", "-HUP"] {
            let sent = Command::new("kill")
                .args([signal, &child.id().to_string()])
                .status()
                .expect("run kill");
            assert!(sent.success());
        }
        send(&mut child, &[Call::Open], &pdf::letter());
        let status = child.wait().expect("the exit");
        assert!(status.success(), "{status:?}");
    }

    /// A child holds its three pipes only, also when the server was itself
    /// started with a descriptor that passes on to its children, and can
    /// open no file or socket and start no process.
    #[test]
    fn child_can_open_and_start_nothing() {
        let mut child = Command::new("/bin/sh")
            .args(["-c", "exec 7</dev/null; exec \"$@\"", "sh", EXE])
            .args(["render-worker", "--parent", &std::process::id().to_string()])
            .args(["--memory-mib", "2048", "--cpu-secs", "120"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("start the worker");
        wait_for_setup(&child);
        let pid = child.id();
        let mut open: Vec<String> = std::fs::read_dir(format!("/proc/{pid}/fd"))
            .expect("the child's descriptors")
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        open.sort();
        let numbers = |name: &str| {
            let line = proc_line(pid, "limits", name);
            line[name.len()..]
                .split_whitespace()
                .take(2)
                .map(str::to_owned)
                .collect::<Vec<_>>()
        };
        let files = numbers("Max open files");
        let processes = numbers("Max processes");
        child.kill().expect("stop the child");
        child.wait().expect("reap the child");
        assert_eq!(open, ["0", "1", "2"]);
        assert_eq!(files, ["3", "3"]);
        assert_eq!(processes, ["0", "0"]);
    }
}
