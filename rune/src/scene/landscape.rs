use rune::{Anim, Color, Curve, Easing, El, LineCap, Shape, ShapeGradient, el, memo};
use wt_ui::{Mood, Sky, Ui, tokens::rgb};

fn canvas() -> Shape {
    Shape::new().view_box(1200., 700.)
}

fn hills(p: Sky) -> Shape {
    canvas()
        .fill_svg(
            "M0 520 C180 440 360 470 520 520 S860 600 1200 470 V700 H0Z",
            p.hill_a.alpha(0.55),
        )
        .fill_svg(
            "M0 590 C220 520 420 560 640 600 S980 640 1200 560 V700 H0Z",
            p.hill_a,
        )
        .fill_svg(
            "M0 650 C260 610 520 640 760 660 S1060 670 1200 640 V700 H0Z",
            p.hill_b,
        )
}

fn coast(p: Sky, x: f32) -> Shape {
    let ink = rgb(0x1d1712);
    let paper = rgb(0xfff6e6);
    let white = Color::WHITE;
    let mut sea=canvas()
        .fill_svg("M140 506 C180 484 222 472 262 480 C296 466 338 468 372 484 C398 490 420 498 438 506Z M688 506 C704 494 728 490 748 497 L768 506Z",p.hill_a.alpha(0.7))
        .rect([0.,505.,1200.,195.],p.hill_a.alpha(0.55))
        .fill_svg("M920 474 L760 446 V502Z",white.alpha(0.22));
    for (y, r) in [(516., 46.), (530., 34.), (545., 24.), (561., 16.)] {
        sea = sea.line(
            [x - r, y],
            [x + r, y],
            3.,
            LineCap::Round,
            white.alpha(0.55),
        );
    }
    sea.stroke_svg("M470 532 q14 -7 28 0 M560 548 q12 -6 24 0 M818 528 q14 -7 28 0 M330 552 q16 -7 32 0 M700 556 q12 -6 24 0 M190 532 q12 -6 24 0 M1010 552 q14 -7 28 0",2.,LineCap::Round,white.alpha(0.5))
        .fill_svg("M0 586 C120 576 240 594 360 584 S600 574 720 584 S960 596 1080 584 S1200 580 1200 580 V700 H0Z",p.hill_a)
        .stroke_svg("M90 612 q18 -8 36 0 M430 606 q16 -7 32 0 M610 618 q18 -8 36 0 M760 604 q16 -7 32 0",2.,LineCap::Round,white.alpha(0.4))
        .line([620.,572.],[620.,522.],2.,LineCap::Round,ink)
        .fill_svg("M624 524 V566 H654Z M616 532 V566 H596Z",paper)
        .fill_svg("M588 572 H656 L644 586 H600Z",p.hill_b)
        .fill_svg("M790 700 V640 C826 602 862 566 902 552 C942 538 990 530 1040 532 C1100 534 1160 550 1200 562 V700Z",p.hill_b)
        .fill_svg("M904 548 L912 452 H936 L944 548Z",paper)
        .fill_svg("M907 516 H941 L943 532 H905Z M910 482 H938 L940 498 H909Z",p.hill_b)
        .rounded_rect([910.,434.,28.,18.],2.,rgb(0xffe7a3))
        .rounded_rect([904.,450.,40.,5.],2.,ink)
        .fill_svg("M904 434 L924 416 L944 434Z",ink)
        .fill_svg("M0 648 C150 634 300 644 430 664 C490 674 528 690 546 700 H0Z",p.hill_b)
}

fn ridge(base: f32, step: usize, low: f32, rise: f32) -> Vec<[f32; 2]> {
    let mut points = vec![[0., 700.]];
    for (i, left) in (0..1200).step_by(step).enumerate() {
        let x = left as f32 + step as f32 / 2.;
        let edge = (x - 600.) / 600.;
        let h = low + rise * edge * edge + ((i * 37) % 11) as f32;
        points.extend([[left as f32, base], [x, base - h]]);
    }
    points.extend([[1200., base], [1200., 700.]]);
    points
}

fn pines(p: Sky) -> Shape {
    let ink = rgb(0x1d1712);
    let mut forest=canvas()
        .fill_svg("M300 560 L470 486 L540 506 L620 455 L700 500 L760 480 L900 560Z",p.hill_a.alpha(0.35))
        .fill_svg("M603 466 L620 455 L638 467 L629 471 L620 465 L611 472Z",Color::WHITE.alpha(0.75))
        .fill(ridge(548.,30,18.,70.),p.hill_a.alpha(0.55))
        .fill_svg("M0 572 C200 556 400 582 600 568 S1000 556 1200 572 V592 C1000 580 800 602 600 590 S200 584 0 598Z",Color::WHITE.alpha(0.3))
        .fill(ridge(604.,46,26.,96.),p.hill_a)
        .rect([676.,584.,44.,26.],p.hill_b)
        .fill_svg("M668 586 L698 562 L728 586Z",ink)
        .rect([708.,562.,7.,14.],ink)
        .rounded_rect([690.,592.,12.,10.],1.5,rgb(0xffe7a3))
        .fill_svg("M0 650 C260 634 520 660 780 652 S1100 638 1200 646 V700 H0Z",p.hill_b);
    for (x, base, h) in [
        (110., 664., 270.),
        (212., 668., 170.),
        (1080., 662., 290.),
        (978., 666., 180.),
    ] {
        for (a, b, w) in [(1., 0.52, 0.55), (0.76, 0.24, 0.78), (0.5, 0., 1.)] {
            let half = h * 0.46 * w;
            forest = forest.fill(
                [
                    [x, base - h * a],
                    [x + half, base - h * b],
                    [x - half, base - h * b],
                ],
                p.hill_b,
            );
        }
    }
    forest
}

fn orbit(t: f32) -> [f32; 2] {
    let angle = std::f32::consts::PI * (1. - t);
    [600. + angle.cos() * 430., 470. - angle.sin() * 300.]
}

fn track() -> El {
    let mut arc = canvas();
    for n in 0..100 {
        let t = n as f32 / 100.;
        arc = arc.line(
            orbit(t),
            orbit(t + 0.002),
            1.6,
            LineCap::Round,
            Color::WHITE.alpha(0.38),
        );
    }
    el().absolute(0., 0.).w_full().h_full().shape(arc)
}

pub fn draw(ui: &Ui, mood: Mood, progress: f32, chosen: &str) -> El {
    let p = Sky::of(mood);
    let [x, y] = orbit(progress.clamp(0., 1.));
    let scale = (ui.width / 1200.).min(ui.height / 700.);
    let r = 150. * scale;
    let sun = Shape::new()
        .rect_gradient(
            [0., 0., 2. * r, 2. * r],
            ShapeGradient::radial(
                [r, r],
                r,
                [(0., Color::WHITE.alpha(0.7)), (1., Color::WHITE.alpha(0.))],
            ),
        )
        .rounded_rect(
            [r - 65. * scale, r - 65. * scale, 130. * scale, 130. * scale],
            65. * scale,
            Color::WHITE.alpha(0.6),
        )
        .rounded_rect(
            [r - 63. * scale, r - 63. * scale, 126. * scale, 126. * scale],
            63. * scale,
            rgb(0xfff6d6),
        );
    let mut sky = el()
        .absolute(0., 0.)
        .w_full()
        .h_full()
        .a11y_hidden()
        .gradient(p.top, p.bottom)
        .child(memo("scene/orbit", (), track))
        .child(
            el().key("scene/sun")
                .absolute(ui.width * x / 1200. - r, ui.height * y / 700. - r)
                .size(2. * r, 2. * r)
                .shape(sun),
        );
    for name in work_time_core::model::SCENERIES {
        let sun_x = if name == "coast" { x.to_bits() } else { 0 };
        let art = memo(format!("scene/art/{name}"), (mood, sun_x), || {
            let shape = match name {
                "pines" => pines(p),
                "coast" => coast(p, x),
                _ => hills(p),
            };
            el().w_full().h_full().shape(shape)
        });
        let layer = el()
            .key(format!("scene/{name}"))
            .absolute(0., 0.)
            .w_full()
            .h_full()
            .child(art)
            .opacity(if chosen == name { 1. } else { 0. });
        sky = sky.child(if ui.reduced_motion {
            layer.opacity_motion(Anim::INSTANT)
        } else {
            layer.opacity_motion(Curve::tween(0.28, Easing::EASE_IN_OUT))
        });
    }
    sky
}
