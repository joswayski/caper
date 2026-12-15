//! Direct2D renderer for the interactive Squishy Caper loading screen, backed
//! by `caper_client::squishy::SquishyCaper`.

use crate::gfx::{Gfx, color};
use caper_client::squishy::{
    BODY_SEGMENTS, BODY_START, LEFT_CHEEK, LEFT_EYE, MOUTH, Mood, ParticleKind, Point, RIGHT_CHEEK,
    RIGHT_EYE, SHINE_CUBIC, SHINE_START, SquishyCaper, TOP_SHINE_CUBIC, TOP_SHINE_START,
};
use std::f32::consts::PI;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::core::*;
use windows_numerics::{Matrix3x2, Vector2};

pub const SIZE: f32 = 160.0;

pub fn to_normalized(x: f32, y: f32, bounds: (f32, f32, f32, f32)) -> (f32, f32) {
    let (bx, by, bw, bh) = bounds;
    let scale = bw.min(bh).max(1.0) / 200.0;
    let cx = bx + bw / 2.0;
    let cy = by + bh / 2.0 + 4.0 * scale;
    let radius = (52.0 * scale).max(1.0);
    ((x - cx) / radius, (y - cy) / radius)
}

fn rotate_around(deg: f32, cx: f32, cy: f32) -> Matrix3x2 {
    scale_rotate_around(1.0, deg, cx, cy)
}

fn scale_rotate_around(s_factor: f32, deg: f32, cx: f32, cy: f32) -> Matrix3x2 {
    let (s, c) = deg.to_radians().sin_cos();
    let a = c * s_factor;
    let b = s * s_factor;
    Matrix3x2 {
        M11: a,
        M12: b,
        M21: -b,
        M22: a,
        M31: cx - cx * a + cy * b,
        M32: cy - cx * b - cy * a,
    }
}

fn smoothstep_unit(t: f32) -> f32 {
    let c = t.clamp(0.0, 1.0);
    c * c * (3.0 - 2.0 * c)
}

fn lerp_f32(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

unsafe fn add_quad(sink: &ID2D1GeometrySink, p0: Vector2, q: Vector2, p2: Vector2) {
    let c1 = Vector2 {
        X: p0.X + (2.0 / 3.0) * (q.X - p0.X),
        Y: p0.Y + (2.0 / 3.0) * (q.Y - p0.Y),
    };
    let c2 = Vector2 {
        X: p2.X + (2.0 / 3.0) * (q.X - p2.X),
        Y: p2.Y + (2.0 / 3.0) * (q.Y - p2.Y),
    };
    unsafe {
        sink.AddBezier(&D2D1_BEZIER_SEGMENT {
            point1: c1,
            point2: c2,
            point3: p2,
        });
    }
}

pub fn draw(
    g: &Gfx,
    dc: &ID2D1DeviceContext,
    bounds: (f32, f32, f32, f32),
    state: &SquishyCaper,
) -> Result<()> {
    let (bx, by, bw, bh) = bounds;
    let scale = bw.min(bh).max(1.0) / 200.0;
    let cx = bx + bw / 2.0;
    let cy = by + bh / 2.0 + 4.0 * scale;
    let radius = 52.0 * scale;

    let map_body = |pt: Point| -> Vector2 {
        let d = state.deform(pt, 0.0);
        Vector2 {
            X: cx + d.x * radius,
            Y: cy + d.y * radius,
        }
    };
    let map_face = |pt: Point, ex: f32, ey: f32| -> Vector2 {
        let d = state.deform(
            Point {
                x: pt.x + ex,
                y: pt.y + ey,
            },
            0.09,
        );
        Vector2 {
            X: cx + d.x * radius,
            Y: cy + d.y * radius,
        }
    };

    unsafe {
        let factory = g.d2d.GetFactory()?;
        let round_style = factory.CreateStrokeStyle(
            &D2D1_STROKE_STYLE_PROPERTIES {
                startCap: D2D1_CAP_STYLE_ROUND,
                endCap: D2D1_CAP_STYLE_ROUND,
                dashCap: D2D1_CAP_STYLE_ROUND,
                lineJoin: D2D1_LINE_JOIN_ROUND,
                ..Default::default()
            },
            None,
        )?;

        // 1. Soft ground shadow
        let total_squish = state.total_squish();
        let shadow_rx =
            ((44.0 + total_squish * 14.0) * (1.0 + state.hop_y * 0.85)).max(20.0) * scale;
        let shadow_ry = ((8.5 + total_squish * 2.0) * (1.0 + state.hop_y * 0.65)).max(4.0) * scale;
        let shadow_cx = cx + state.pull_x * radius * 0.24;
        let shadow_cy = cy + 54.0 * scale;
        let shadow_alpha = (0.28 + state.hop_y * 0.4).max(0.10)
            * if crate::theme::is_light() { 0.48 } else { 1.0 };
        let shadow_brush = dc.CreateSolidColorBrush(&color(0x0F172A, shadow_alpha), None)?;
        dc.FillEllipse(
            &D2D1_ELLIPSE {
                point: Vector2 {
                    X: shadow_cx,
                    Y: shadow_cy,
                },
                radiusX: shadow_rx,
                radiusY: shadow_ry,
            },
            &shadow_brush,
        );

        // 2. Malleable Caper berry body
        let body = factory.CreatePathGeometry()?;
        let sink = body.Open()?;
        sink.BeginFigure(map_body(BODY_START), D2D1_FIGURE_BEGIN_FILLED);
        for seg in BODY_SEGMENTS {
            sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                point1: map_body(seg.c1),
                point2: map_body(seg.c2),
                point3: map_body(seg.to),
            });
        }
        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        sink.Close()?;

        let body_stroke = dc.CreateSolidColorBrush(&color(0x375426, 1.0), None)?;
        dc.FillGeometry(&body, &g.brushes.caper, None);
        dc.DrawGeometry(&body, &body_stroke, 1.5 * scale, &round_style);

        // 3. Highlights
        let top_shine = factory.CreatePathGeometry()?;
        let ts = top_shine.Open()?;
        ts.BeginFigure(map_body(TOP_SHINE_START), D2D1_FIGURE_BEGIN_HOLLOW);
        ts.AddBezier(&D2D1_BEZIER_SEGMENT {
            point1: map_body(TOP_SHINE_CUBIC.c1),
            point2: map_body(TOP_SHINE_CUBIC.c2),
            point3: map_body(TOP_SHINE_CUBIC.to),
        });
        ts.EndFigure(D2D1_FIGURE_END_OPEN);
        ts.Close()?;
        let top_shine_brush = dc.CreateSolidColorBrush(&color(0x7AA85C, 0.55), None)?;
        dc.DrawGeometry(&top_shine, &top_shine_brush, 4.2 * scale, &round_style);

        let shine = factory.CreatePathGeometry()?;
        let ss = shine.Open()?;
        ss.BeginFigure(map_body(SHINE_START), D2D1_FIGURE_BEGIN_HOLLOW);
        ss.AddBezier(&D2D1_BEZIER_SEGMENT {
            point1: map_body(SHINE_CUBIC.c1),
            point2: map_body(SHINE_CUBIC.c2),
            point3: map_body(SHINE_CUBIC.to),
        });
        ss.EndFigure(D2D1_FIGURE_END_OPEN);
        ss.Close()?;
        let shine_brush = dc.CreateSolidColorBrush(&color(0xC0E0A8, 0.42), None)?;
        dc.DrawGeometry(&shine, &shine_brush, 3.1 * scale, &round_style);

        // 4. Face
        let tilt_deg = state.spin.to_degrees() - 16.0;
        let gaze_x = state.look_x * 0.165;
        let gaze_y = state.look_y * 0.115;
        let left_eye = map_face(LEFT_EYE, gaze_x, gaze_y);
        let right_eye = map_face(RIGHT_EYE, gaze_x, gaze_y);
        let mouth = map_face(MOUTH, gaze_x * 0.52, gaze_y * 0.42);

        let mut base_transform = Matrix3x2::default();
        dc.GetTransform(&mut base_transform);

        let blush_alpha = state.blush_opacity();
        if blush_alpha > 0.02 {
            let blush = dc.CreateSolidColorBrush(&color(0xEA8383, blush_alpha), None)?;
            for cheek in [
                map_face(LEFT_CHEEK, gaze_x * 0.3, gaze_y * 0.25),
                map_face(RIGHT_CHEEK, gaze_x * 0.3, gaze_y * 0.25),
            ] {
                dc.SetTransform(&(rotate_around(tilt_deg, cheek.X, cheek.Y) * base_transform));
                dc.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: cheek,
                        radiusX: 6.4 * scale,
                        radiusY: 4.0 * scale,
                    },
                    &blush,
                );
            }
            dc.SetTransform(&base_transform);
        }

        let ink = dc.CreateSolidColorBrush(&color(0x162111, 1.0), None)?;
        let glint = dc.CreateSolidColorBrush(&color(0xF4F4F6, 1.0), None)?;
        let is_blinking = state.mood == Mood::Idle && state.blink_progress > 0.35;
        let eye_scale_y = if is_blinking {
            (1.0 - state.blink_progress * 0.9).max(0.14)
        } else {
            1.0
        };

        if state.mood == Mood::Cool {
            dc.DrawLine(left_eye, right_eye, &ink, 2.3 * scale, &round_style);
        }
        let dizzy_recover = state.dizzy_recovery();
        draw_eye(
            &factory,
            dc,
            &base_transform,
            left_eye,
            state.mood,
            true,
            scale,
            eye_scale_y,
            state.elapsed,
            state.dizzy_spin,
            dizzy_recover,
            tilt_deg,
            &ink,
            &glint,
            &round_style,
        )?;
        draw_eye(
            &factory,
            dc,
            &base_transform,
            right_eye,
            state.mood,
            false,
            scale,
            eye_scale_y,
            state.elapsed,
            state.dizzy_spin,
            dizzy_recover,
            tilt_deg,
            &ink,
            &glint,
            &round_style,
        )?;
        draw_mouth(
            &factory,
            dc,
            &base_transform,
            mouth,
            state.mood,
            scale,
            tilt_deg,
            dizzy_recover,
            &ink,
            &round_style,
        )?;

        if state.mood == Mood::Worried {
            let sweat = dc.CreateSolidColorBrush(&color(0x78B9F7, 0.85), None)?;
            let sx = right_eye.X + 15.0 * scale;
            let sy = right_eye.Y - 12.0 * scale;
            let drop = factory.CreatePathGeometry()?;
            let s = drop.Open()?;
            s.BeginFigure(Vector2 { X: sx, Y: sy }, D2D1_FIGURE_BEGIN_FILLED);
            s.AddBezier(&D2D1_BEZIER_SEGMENT {
                point1: Vector2 {
                    X: sx + 4.0 * scale,
                    Y: sy + 7.0 * scale,
                },
                point2: Vector2 {
                    X: sx + 4.0 * scale,
                    Y: sy + 13.0 * scale,
                },
                point3: Vector2 {
                    X: sx,
                    Y: sy + 13.0 * scale,
                },
            });
            s.AddBezier(&D2D1_BEZIER_SEGMENT {
                point1: Vector2 {
                    X: sx - 4.0 * scale,
                    Y: sy + 13.0 * scale,
                },
                point2: Vector2 {
                    X: sx - 4.0 * scale,
                    Y: sy + 7.0 * scale,
                },
                point3: Vector2 { X: sx, Y: sy },
            });
            s.EndFigure(D2D1_FIGURE_END_CLOSED);
            s.Close()?;
            dc.FillGeometry(&drop, &sweat, None);
        }

        // 5. Floating particles
        for p in &state.particles {
            let life = (1.0 - p.age / p.max_age).clamp(0.0, 1.0);
            let px = cx + p.x * radius;
            let py = cy + p.y * radius;
            let r = p.size * radius * (0.65 + 0.5 * (life * PI).sin());
            dc.SetTransform(&(rotate_around(p.rotation.to_degrees(), px, py) * base_transform));
            match p.kind {
                ParticleKind::Bubble => {
                    let b = dc.CreateSolidColorBrush(&color(0x7AA85C, life * 0.85), None)?;
                    dc.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: Vector2 { X: px, Y: py },
                            radiusX: r,
                            radiusY: r,
                        },
                        &b,
                    );
                }
                ParticleKind::Star => {
                    let b = dc.CreateSolidColorBrush(&color(0xE2C36B, life), None)?;
                    let star = factory.CreatePathGeometry()?;
                    let s = star.Open()?;
                    for i in 0..8 {
                        let rad = if i % 2 == 0 { r * 1.15 } else { r * 0.48 };
                        let a = (i as f32) * PI / 4.0 - PI / 2.0;
                        let pt = Vector2 {
                            X: px + a.cos() * rad,
                            Y: py + a.sin() * rad,
                        };
                        if i == 0 {
                            s.BeginFigure(pt, D2D1_FIGURE_BEGIN_FILLED);
                        } else {
                            s.AddLine(pt);
                        }
                    }
                    s.EndFigure(D2D1_FIGURE_END_CLOSED);
                    s.Close()?;
                    dc.FillGeometry(&star, &b, None);
                }
                ParticleKind::Heart => {
                    let b = dc.CreateSolidColorBrush(&color(0xEB8090, life), None)?;
                    let heart = factory.CreatePathGeometry()?;
                    let s = heart.Open()?;
                    s.BeginFigure(
                        Vector2 {
                            X: px,
                            Y: py + r * 0.75,
                        },
                        D2D1_FIGURE_BEGIN_FILLED,
                    );
                    s.AddBezier(&D2D1_BEZIER_SEGMENT {
                        point1: Vector2 {
                            X: px - r * 1.2,
                            Y: py,
                        },
                        point2: Vector2 {
                            X: px - r * 0.85,
                            Y: py - r * 0.95,
                        },
                        point3: Vector2 {
                            X: px,
                            Y: py - r * 0.25,
                        },
                    });
                    s.AddBezier(&D2D1_BEZIER_SEGMENT {
                        point1: Vector2 {
                            X: px + r * 0.85,
                            Y: py - r * 0.95,
                        },
                        point2: Vector2 {
                            X: px + r * 1.2,
                            Y: py,
                        },
                        point3: Vector2 {
                            X: px,
                            Y: py + r * 0.75,
                        },
                    });
                    s.EndFigure(D2D1_FIGURE_END_CLOSED);
                    s.Close()?;
                    dc.FillGeometry(&heart, &b, None);
                }
            }
        }
        dc.SetTransform(&base_transform);
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_eye(
    factory: &ID2D1Factory,
    dc: &ID2D1DeviceContext,
    base: &Matrix3x2,
    pt: Vector2,
    mood: Mood,
    is_left: bool,
    scale: f32,
    eye_scale_y: f32,
    elapsed: f32,
    dizzy_spin: f32,
    dizzy_recover: f32,
    tilt_deg: f32,
    ink: &ID2D1SolidColorBrush,
    glint: &ID2D1SolidColorBrush,
    round: &ID2D1StrokeStyle,
) -> Result<()> {
    unsafe {
        match mood {
            Mood::Squished => {
                dc.SetTransform(&(rotate_around(tilt_deg, pt.X, pt.Y) * *base));
                let dir = if is_left { 1.0 } else { -1.0 };
                let path = factory.CreatePathGeometry()?;
                let s = path.Open()?;
                s.BeginFigure(
                    Vector2 {
                        X: pt.X - 4.5 * dir * scale,
                        Y: pt.Y - 3.8 * scale,
                    },
                    D2D1_FIGURE_BEGIN_HOLLOW,
                );
                s.AddLine(Vector2 {
                    X: pt.X + 3.2 * dir * scale,
                    Y: pt.Y,
                });
                s.AddLine(Vector2 {
                    X: pt.X - 4.5 * dir * scale,
                    Y: pt.Y + 3.8 * scale,
                });
                s.EndFigure(D2D1_FIGURE_END_OPEN);
                s.Close()?;
                dc.DrawGeometry(&path, ink, 3.2 * scale, round);
            }
            Mood::Happy => {
                dc.SetTransform(&(rotate_around(tilt_deg, pt.X, pt.Y) * *base));
                let path = factory.CreatePathGeometry()?;
                let s = path.Open()?;
                let p0 = Vector2 {
                    X: pt.X - 4.8 * scale,
                    Y: pt.Y + 1.5 * scale,
                };
                s.BeginFigure(p0, D2D1_FIGURE_BEGIN_HOLLOW);
                add_quad(
                    &s,
                    p0,
                    Vector2 {
                        X: pt.X,
                        Y: pt.Y - 5.5 * scale,
                    },
                    Vector2 {
                        X: pt.X + 4.8 * scale,
                        Y: pt.Y + 1.5 * scale,
                    },
                );
                s.EndFigure(D2D1_FIGURE_END_OPEN);
                s.Close()?;
                dc.DrawGeometry(&path, ink, 3.2 * scale, round);
            }
            Mood::Stretched => {
                dc.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: pt,
                        radiusX: 5.4 * scale,
                        radiusY: 5.4 * scale,
                    },
                    ink,
                );
                dc.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: Vector2 {
                            X: pt.X - 1.7 * scale,
                            Y: pt.Y - 1.8 * scale,
                        },
                        radiusX: 1.8 * scale,
                        radiusY: 1.8 * scale,
                    },
                    glint,
                );
            }
            Mood::Dizzy => {
                let spin = (dizzy_spin.to_degrees() * if is_left { 1.0 } else { -1.0 }) % 360.0;
                let spiral_alpha = 1.0 - smoothstep_unit(dizzy_recover / 0.82);
                let spiral_scale = 1.0 - 0.35 * dizzy_recover;
                if spiral_alpha > 0.01 {
                    dc.SetTransform(&(scale_rotate_around(spiral_scale, spin, pt.X, pt.Y) * *base));
                    let spiral_ink =
                        dc.CreateSolidColorBrush(&color(0x162111, spiral_alpha), None)?;
                    let path = factory.CreatePathGeometry()?;
                    let s = path.Open()?;
                    let steps = 20;
                    for i in 0..=steps {
                        let t = i as f32 / steps as f32;
                        let a = t * PI * 3.8;
                        let r = t * 5.0 * scale;
                        let p = Vector2 {
                            X: pt.X + a.cos() * r,
                            Y: pt.Y + a.sin() * r,
                        };
                        if i == 0 {
                            s.BeginFigure(p, D2D1_FIGURE_BEGIN_HOLLOW);
                        } else {
                            s.AddLine(p);
                        }
                    }
                    s.EndFigure(D2D1_FIGURE_END_OPEN);
                    s.Close()?;
                    dc.DrawGeometry(&path, &spiral_ink, 2.2 * scale, round);
                }
                let normal_alpha = smoothstep_unit((dizzy_recover - 0.22) / 0.78);
                if normal_alpha > 0.01 {
                    dc.SetTransform(&(rotate_around(tilt_deg, pt.X, pt.Y) * *base));
                    let normal_ink =
                        dc.CreateSolidColorBrush(&color(0x162111, normal_alpha), None)?;
                    dc.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: pt,
                            radiusX: 4.4 * scale,
                            radiusY: 4.4 * (0.45 + 0.55 * normal_alpha) * scale,
                        },
                        &normal_ink,
                    );
                }
            }
            Mood::Yay => {
                dc.SetTransform(&(rotate_around(tilt_deg, pt.X, pt.Y) * *base));
                let dot = |x: f32, y: f32, r: f32| D2D1_ELLIPSE {
                    point: Vector2 {
                        X: pt.X + x * scale,
                        Y: pt.Y + y * scale,
                    },
                    radiusX: r * scale,
                    radiusY: r * scale,
                };
                dc.FillEllipse(&dot(0.0, 0.2, 5.8), ink);
                dc.FillEllipse(&dot(-1.9, -1.8, 2.0), glint);
                dc.FillEllipse(&dot(1.9, 1.7, 1.0), glint);
            }
            Mood::Cool => {
                // Sunglasses lens; the bridge between the lenses is drawn with the face.
                dc.SetTransform(&(rotate_around(tilt_deg, pt.X, pt.Y) * *base));
                let at = |x: f32, y: f32| Vector2 {
                    X: pt.X + x * scale,
                    Y: pt.Y + y * scale,
                };
                let lens = factory.CreatePathGeometry()?;
                let s = lens.Open()?;
                s.BeginFigure(at(-6.4, -3.2), D2D1_FIGURE_BEGIN_FILLED);
                s.AddLine(at(6.4, -3.2));
                s.AddBezier(&D2D1_BEZIER_SEGMENT {
                    point1: at(6.4, 2.4),
                    point2: at(4.2, 4.6),
                    point3: at(0.0, 4.6),
                });
                s.AddBezier(&D2D1_BEZIER_SEGMENT {
                    point1: at(-4.2, 4.6),
                    point2: at(-6.4, 2.4),
                    point3: at(-6.4, -3.2),
                });
                s.EndFigure(D2D1_FIGURE_END_CLOSED);
                s.Close()?;
                dc.FillGeometry(&lens, ink, None);
                let shine = factory.CreatePathGeometry()?;
                let s = shine.Open()?;
                s.BeginFigure(at(-4.2, -1.8), D2D1_FIGURE_BEGIN_FILLED);
                s.AddLine(at(-2.4, -1.8));
                s.AddLine(at(-3.6, 1.6));
                s.AddLine(at(-4.8, 1.6));
                s.EndFigure(D2D1_FIGURE_END_CLOSED);
                s.Close()?;
                dc.FillGeometry(&shine, glint, None);
            }
            Mood::Blep | Mood::Wink => {
                if is_left {
                    dc.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: pt,
                            radiusX: 5.0 * scale,
                            radiusY: 5.0 * scale,
                        },
                        ink,
                    );
                    dc.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: Vector2 {
                                X: pt.X - 1.4 * scale,
                                Y: pt.Y - 1.5 * scale,
                            },
                            radiusX: 1.5 * scale,
                            radiusY: 1.5 * scale,
                        },
                        glint,
                    );
                } else {
                    dc.SetTransform(&(rotate_around(tilt_deg, pt.X, pt.Y) * *base));
                    let path = factory.CreatePathGeometry()?;
                    let s = path.Open()?;
                    let p0 = Vector2 {
                        X: pt.X - 4.5 * scale,
                        Y: pt.Y + 0.5 * scale,
                    };
                    s.BeginFigure(p0, D2D1_FIGURE_BEGIN_HOLLOW);
                    add_quad(
                        &s,
                        p0,
                        Vector2 {
                            X: pt.X,
                            Y: pt.Y - 4.5 * scale,
                        },
                        Vector2 {
                            X: pt.X + 4.5 * scale,
                            Y: pt.Y + 0.5 * scale,
                        },
                    );
                    s.EndFigure(D2D1_FIGURE_END_OPEN);
                    s.Close()?;
                    dc.DrawGeometry(&path, ink, 3.2 * scale, round);
                }
            }
            Mood::Worried => {
                dc.SetTransform(&(rotate_around(tilt_deg, pt.X, pt.Y) * *base));
                dc.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: Vector2 {
                            X: pt.X,
                            Y: pt.Y + 0.8 * scale,
                        },
                        radiusX: 3.6 * scale,
                        radiusY: 3.6 * scale,
                    },
                    ink,
                );
                let (a, b) = if is_left {
                    (
                        Vector2 {
                            X: pt.X - 5.0 * scale,
                            Y: pt.Y - 4.5 * scale,
                        },
                        Vector2 {
                            X: pt.X + 3.5 * scale,
                            Y: pt.Y - 6.8 * scale,
                        },
                    )
                } else {
                    (
                        Vector2 {
                            X: pt.X - 3.5 * scale,
                            Y: pt.Y - 6.8 * scale,
                        },
                        Vector2 {
                            X: pt.X + 5.0 * scale,
                            Y: pt.Y - 4.5 * scale,
                        },
                    )
                };
                dc.DrawLine(a, b, ink, 2.3 * scale, round);
            }
            Mood::Love => {
                dc.SetTransform(&(rotate_around(tilt_deg, pt.X, pt.Y) * *base));
                let r = 5.6 * scale;
                let cy = pt.Y + 0.4 * scale;
                let heart = factory.CreatePathGeometry()?;
                let s = heart.Open()?;
                s.BeginFigure(
                    Vector2 {
                        X: pt.X,
                        Y: cy + r * 0.75,
                    },
                    D2D1_FIGURE_BEGIN_FILLED,
                );
                s.AddBezier(&D2D1_BEZIER_SEGMENT {
                    point1: Vector2 {
                        X: pt.X - r * 1.2,
                        Y: cy,
                    },
                    point2: Vector2 {
                        X: pt.X - r * 0.85,
                        Y: cy - r * 0.95,
                    },
                    point3: Vector2 {
                        X: pt.X,
                        Y: cy - r * 0.25,
                    },
                });
                s.AddBezier(&D2D1_BEZIER_SEGMENT {
                    point1: Vector2 {
                        X: pt.X + r * 0.85,
                        Y: cy - r * 0.95,
                    },
                    point2: Vector2 {
                        X: pt.X + r * 1.2,
                        Y: cy,
                    },
                    point3: Vector2 {
                        X: pt.X,
                        Y: cy + r * 0.75,
                    },
                });
                s.EndFigure(D2D1_FIGURE_END_CLOSED);
                s.Close()?;
                let pink = dc.CreateSolidColorBrush(&color(0xEB8090, 1.0), None)?;
                dc.FillGeometry(&heart, &pink, None);
                dc.DrawGeometry(&heart, ink, 1.2 * scale, round);
            }
            Mood::Starry => {
                let wobble = (elapsed * 8.0).sin() * 10.0;
                dc.SetTransform(&(rotate_around(tilt_deg + wobble, pt.X, pt.Y) * *base));
                let star = factory.CreatePathGeometry()?;
                let s = star.Open()?;
                for i in 0..8 {
                    let rad = if i % 2 == 0 { 6.2 * scale } else { 2.7 * scale };
                    let a = (i as f32) * PI / 4.0 - PI / 2.0;
                    let p = Vector2 {
                        X: pt.X + a.cos() * rad,
                        Y: pt.Y + a.sin() * rad,
                    };
                    if i == 0 {
                        s.BeginFigure(p, D2D1_FIGURE_BEGIN_FILLED);
                    } else {
                        s.AddLine(p);
                    }
                }
                s.EndFigure(D2D1_FIGURE_END_CLOSED);
                s.Close()?;
                let gold = dc.CreateSolidColorBrush(&color(0xE2C36B, 1.0), None)?;
                dc.FillGeometry(&star, &gold, None);
                dc.DrawGeometry(&star, ink, 1.2 * scale, round);
            }
            Mood::Smug => {
                dc.SetTransform(&(rotate_around(tilt_deg, pt.X, pt.Y) * *base));
                let half = factory.CreatePathGeometry()?;
                let s = half.Open()?;
                let p0 = Vector2 {
                    X: pt.X - 4.8 * scale,
                    Y: pt.Y - 1.2 * scale,
                };
                let p1 = Vector2 {
                    X: pt.X + 4.8 * scale,
                    Y: pt.Y - 1.2 * scale,
                };
                s.BeginFigure(p0, D2D1_FIGURE_BEGIN_FILLED);
                s.AddLine(p1);
                add_quad(
                    &s,
                    p1,
                    Vector2 {
                        X: pt.X,
                        Y: pt.Y + 7.2 * scale,
                    },
                    p0,
                );
                s.EndFigure(D2D1_FIGURE_END_CLOSED);
                s.Close()?;
                dc.FillGeometry(&half, ink, None);
                dc.DrawLine(
                    Vector2 {
                        X: pt.X - 5.4 * scale,
                        Y: pt.Y - 1.4 * scale,
                    },
                    Vector2 {
                        X: pt.X + 5.4 * scale,
                        Y: pt.Y - 1.4 * scale,
                    },
                    ink,
                    2.3 * scale,
                    round,
                );
            }
            Mood::Shy => {
                dc.SetTransform(&(rotate_around(tilt_deg, pt.X, pt.Y) * *base));
                let path = factory.CreatePathGeometry()?;
                let s = path.Open()?;
                let p0 = Vector2 {
                    X: pt.X - 4.2 * scale,
                    Y: pt.Y - 0.8 * scale,
                };
                s.BeginFigure(p0, D2D1_FIGURE_BEGIN_HOLLOW);
                add_quad(
                    &s,
                    p0,
                    Vector2 {
                        X: pt.X,
                        Y: pt.Y + 3.6 * scale,
                    },
                    Vector2 {
                        X: pt.X + 4.2 * scale,
                        Y: pt.Y - 0.8 * scale,
                    },
                );
                s.EndFigure(D2D1_FIGURE_END_OPEN);
                s.Close()?;
                dc.DrawGeometry(&path, ink, 3.2 * scale, round);
            }
            Mood::Giggle => {
                dc.SetTransform(&(rotate_around(tilt_deg, pt.X, pt.Y) * *base));
                let dir = if is_left { 1.0 } else { -1.0 };
                let path = factory.CreatePathGeometry()?;
                let s = path.Open()?;
                s.BeginFigure(
                    Vector2 {
                        X: pt.X - 4.6 * dir * scale,
                        Y: pt.Y - 3.2 * scale,
                    },
                    D2D1_FIGURE_BEGIN_HOLLOW,
                );
                s.AddLine(Vector2 {
                    X: pt.X + 3.2 * dir * scale,
                    Y: pt.Y + 0.4 * scale,
                });
                s.AddLine(Vector2 {
                    X: pt.X - 4.6 * dir * scale,
                    Y: pt.Y + 3.8 * scale,
                });
                s.EndFigure(D2D1_FIGURE_END_OPEN);
                s.Close()?;
                dc.DrawGeometry(&path, ink, 3.2 * scale, round);
            }
            Mood::Surprised => {
                dc.SetTransform(&(rotate_around(tilt_deg, pt.X, pt.Y) * *base));
                dc.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: Vector2 {
                            X: pt.X,
                            Y: pt.Y + 0.6 * scale,
                        },
                        radiusX: 5.2 * scale,
                        radiusY: 5.2 * scale,
                    },
                    ink,
                );
                dc.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: Vector2 {
                            X: pt.X - 1.6 * scale,
                            Y: pt.Y - 1.1 * scale,
                        },
                        radiusX: 1.9 * scale,
                        radiusY: 1.9 * scale,
                    },
                    glint,
                );
                let brow = factory.CreatePathGeometry()?;
                let s = brow.Open()?;
                let p0 = Vector2 {
                    X: pt.X - 4.4 * scale,
                    Y: pt.Y - 6.6 * scale,
                };
                s.BeginFigure(p0, D2D1_FIGURE_BEGIN_HOLLOW);
                add_quad(
                    &s,
                    p0,
                    Vector2 {
                        X: pt.X,
                        Y: pt.Y - 9.2 * scale,
                    },
                    Vector2 {
                        X: pt.X + 4.4 * scale,
                        Y: pt.Y - 6.6 * scale,
                    },
                );
                s.EndFigure(D2D1_FIGURE_END_OPEN);
                s.Close()?;
                dc.DrawGeometry(&brow, ink, 2.3 * scale, round);
            }
            Mood::Sleepy => {
                dc.SetTransform(&(rotate_around(tilt_deg, pt.X, pt.Y) * *base));
                let arc = factory.CreatePathGeometry()?;
                let s = arc.Open()?;
                let p0 = Vector2 {
                    X: pt.X - 4.6 * scale,
                    Y: pt.Y + 0.2 * scale,
                };
                s.BeginFigure(p0, D2D1_FIGURE_BEGIN_HOLLOW);
                add_quad(
                    &s,
                    p0,
                    Vector2 {
                        X: pt.X,
                        Y: pt.Y + 4.4 * scale,
                    },
                    Vector2 {
                        X: pt.X + 4.6 * scale,
                        Y: pt.Y + 0.2 * scale,
                    },
                );
                s.EndFigure(D2D1_FIGURE_END_OPEN);
                s.Close()?;
                dc.DrawGeometry(&arc, ink, 2.3 * scale, round);
                dc.DrawLine(
                    Vector2 {
                        X: pt.X - 4.4 * scale,
                        Y: pt.Y - 2.6 * scale,
                    },
                    Vector2 {
                        X: pt.X + 4.4 * scale,
                        Y: pt.Y - 2.6 * scale,
                    },
                    ink,
                    2.3 * scale,
                    round,
                );
            }
            Mood::Idle => {
                dc.SetTransform(&(rotate_around(tilt_deg, pt.X, pt.Y) * *base));
                dc.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: pt,
                        radiusX: 4.4 * scale,
                        radiusY: 4.4 * eye_scale_y * scale,
                    },
                    ink,
                );
            }
        }
        dc.SetTransform(base);
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_mouth(
    factory: &ID2D1Factory,
    dc: &ID2D1DeviceContext,
    base: &Matrix3x2,
    pt: Vector2,
    mood: Mood,
    scale: f32,
    tilt_deg: f32,
    dizzy_recover: f32,
    ink: &ID2D1SolidColorBrush,
    round: &ID2D1StrokeStyle,
) -> Result<()> {
    unsafe {
        dc.SetTransform(&(rotate_around(tilt_deg, pt.X, pt.Y) * *base));
        match mood {
            Mood::Squished => {
                dc.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: Vector2 {
                            X: pt.X,
                            Y: pt.Y + 1.0 * scale,
                        },
                        radiusX: 3.1 * scale,
                        radiusY: 2.4 * scale,
                    },
                    ink,
                );
            }
            Mood::Stretched => {
                dc.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: Vector2 {
                            X: pt.X,
                            Y: pt.Y + 1.5 * scale,
                        },
                        radiusX: 4.2 * scale,
                        radiusY: 5.4 * scale,
                    },
                    ink,
                );
            }
            Mood::Happy | Mood::Love | Mood::Starry => {
                let path = factory.CreatePathGeometry()?;
                let s = path.Open()?;
                let p0 = Vector2 {
                    X: pt.X - 7.5 * scale,
                    Y: pt.Y - 1.2 * scale,
                };
                s.BeginFigure(p0, D2D1_FIGURE_BEGIN_HOLLOW);
                add_quad(
                    &s,
                    p0,
                    Vector2 {
                        X: pt.X,
                        Y: pt.Y + 8.5 * scale,
                    },
                    Vector2 {
                        X: pt.X + 7.5 * scale,
                        Y: pt.Y - 1.2 * scale,
                    },
                );
                s.EndFigure(D2D1_FIGURE_END_OPEN);
                s.Close()?;
                dc.DrawGeometry(&path, ink, 3.2 * scale, round);
            }
            Mood::Blep => {
                let smile = factory.CreatePathGeometry()?;
                let s = smile.Open()?;
                let p0 = Vector2 {
                    X: pt.X - 6.5 * scale,
                    Y: pt.Y - 0.5 * scale,
                };
                s.BeginFigure(p0, D2D1_FIGURE_BEGIN_HOLLOW);
                add_quad(
                    &s,
                    p0,
                    Vector2 {
                        X: pt.X,
                        Y: pt.Y + 4.5 * scale,
                    },
                    Vector2 {
                        X: pt.X + 6.5 * scale,
                        Y: pt.Y - 0.5 * scale,
                    },
                );
                s.EndFigure(D2D1_FIGURE_END_OPEN);
                s.Close()?;
                dc.DrawGeometry(&smile, ink, 3.0 * scale, round);

                let tongue = factory.CreatePathGeometry()?;
                let t = tongue.Open()?;
                t.BeginFigure(
                    Vector2 {
                        X: pt.X - 2.6 * scale,
                        Y: pt.Y + 1.8 * scale,
                    },
                    D2D1_FIGURE_BEGIN_FILLED,
                );
                t.AddBezier(&D2D1_BEZIER_SEGMENT {
                    point1: Vector2 {
                        X: pt.X - 3.2 * scale,
                        Y: pt.Y + 8.8 * scale,
                    },
                    point2: Vector2 {
                        X: pt.X + 3.8 * scale,
                        Y: pt.Y + 8.8 * scale,
                    },
                    point3: Vector2 {
                        X: pt.X + 3.2 * scale,
                        Y: pt.Y + 1.8 * scale,
                    },
                });
                t.EndFigure(D2D1_FIGURE_END_CLOSED);
                t.Close()?;
                let pink = dc.CreateSolidColorBrush(&color(0xE87282, 1.0), None)?;
                dc.FillGeometry(&tongue, &pink, None);
                dc.DrawGeometry(&tongue, ink, 1.8 * scale, round);
            }
            Mood::Dizzy => {
                let wave = factory.CreatePathGeometry()?;
                let s = wave.Open()?;
                let p0 = Vector2 {
                    X: pt.X + lerp_f32(-7.5, -6.4, dizzy_recover) * scale,
                    Y: pt.Y + lerp_f32(1.0, -0.4, dizzy_recover) * scale,
                };
                let mid = Vector2 {
                    X: pt.X,
                    Y: pt.Y + lerp_f32(1.0, 2.2, dizzy_recover) * scale,
                };
                s.BeginFigure(p0, D2D1_FIGURE_BEGIN_HOLLOW);
                add_quad(
                    &s,
                    p0,
                    Vector2 {
                        X: pt.X + lerp_f32(-3.8, -3.2, dizzy_recover) * scale,
                        Y: pt.Y + lerp_f32(-3.0, 2.4, dizzy_recover) * scale,
                    },
                    mid,
                );
                add_quad(
                    &s,
                    mid,
                    Vector2 {
                        X: pt.X + lerp_f32(3.8, 3.2, dizzy_recover) * scale,
                        Y: pt.Y + lerp_f32(5.0, 2.0, dizzy_recover) * scale,
                    },
                    Vector2 {
                        X: pt.X + lerp_f32(7.5, 6.4, dizzy_recover) * scale,
                        Y: pt.Y + lerp_f32(1.0, -1.2, dizzy_recover) * scale,
                    },
                );
                s.EndFigure(D2D1_FIGURE_END_OPEN);
                s.Close()?;
                dc.DrawGeometry(&wave, ink, lerp_f32(2.3, 3.2, dizzy_recover) * scale, round);
            }
            Mood::Worried => {
                let frown = factory.CreatePathGeometry()?;
                let s = frown.Open()?;
                let p0 = Vector2 {
                    X: pt.X - 5.5 * scale,
                    Y: pt.Y + 3.2 * scale,
                };
                s.BeginFigure(p0, D2D1_FIGURE_BEGIN_HOLLOW);
                add_quad(
                    &s,
                    p0,
                    Vector2 {
                        X: pt.X,
                        Y: pt.Y - 2.5 * scale,
                    },
                    Vector2 {
                        X: pt.X + 5.5 * scale,
                        Y: pt.Y + 3.2 * scale,
                    },
                );
                s.EndFigure(D2D1_FIGURE_END_OPEN);
                s.Close()?;
                dc.DrawGeometry(&frown, ink, 2.3 * scale, round);
            }
            Mood::Yay => {
                let at = |x: f32, y: f32| Vector2 {
                    X: pt.X + x * scale,
                    Y: pt.Y + y * scale,
                };
                let open = factory.CreatePathGeometry()?;
                let s = open.Open()?;
                s.BeginFigure(at(-7.8, -1.6), D2D1_FIGURE_BEGIN_FILLED);
                s.AddLine(at(7.8, -1.6));
                add_quad(&s, at(7.8, -1.6), at(0.0, 12.4), at(-7.8, -1.6));
                s.EndFigure(D2D1_FIGURE_END_CLOSED);
                s.Close()?;
                dc.FillGeometry(&open, ink, None);
                let pink = dc.CreateSolidColorBrush(&color(0xE87282, 1.0), None)?;
                dc.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: at(0.0, 3.6),
                        radiusX: 3.2 * scale,
                        radiusY: 1.6 * scale,
                    },
                    &pink,
                );
            }
            Mood::Wink => {
                let at = |x: f32, y: f32| Vector2 {
                    X: pt.X + x * scale,
                    Y: pt.Y + y * scale,
                };
                let open = factory.CreatePathGeometry()?;
                let s = open.Open()?;
                s.BeginFigure(at(-6.6, -1.2), D2D1_FIGURE_BEGIN_FILLED);
                s.AddLine(at(7.2, -2.6));
                add_quad(&s, at(7.2, -2.6), at(1.6, 9.6), at(-6.6, -1.2));
                s.EndFigure(D2D1_FIGURE_END_CLOSED);
                s.Close()?;
                dc.FillGeometry(&open, ink, None);
            }
            Mood::Smug | Mood::Cool => {
                let smirk = factory.CreatePathGeometry()?;
                let s = smirk.Open()?;
                let p0 = Vector2 {
                    X: pt.X - 5.5 * scale,
                    Y: pt.Y + 1.6 * scale,
                };
                s.BeginFigure(p0, D2D1_FIGURE_BEGIN_HOLLOW);
                add_quad(
                    &s,
                    p0,
                    Vector2 {
                        X: pt.X + 1.2 * scale,
                        Y: pt.Y + 3.8 * scale,
                    },
                    Vector2 {
                        X: pt.X + 6.8 * scale,
                        Y: pt.Y - 2.2 * scale,
                    },
                );
                s.EndFigure(D2D1_FIGURE_END_OPEN);
                s.Close()?;
                dc.DrawGeometry(&smirk, ink, 3.2 * scale, round);
            }
            Mood::Shy => {
                let w = factory.CreatePathGeometry()?;
                let s = w.Open()?;
                let p0 = Vector2 {
                    X: pt.X - 5.4 * scale,
                    Y: pt.Y + 0.4 * scale,
                };
                let mid = Vector2 {
                    X: pt.X,
                    Y: pt.Y + 0.6 * scale,
                };
                s.BeginFigure(p0, D2D1_FIGURE_BEGIN_HOLLOW);
                add_quad(
                    &s,
                    p0,
                    Vector2 {
                        X: pt.X - 2.7 * scale,
                        Y: pt.Y + 3.8 * scale,
                    },
                    mid,
                );
                add_quad(
                    &s,
                    mid,
                    Vector2 {
                        X: pt.X + 2.7 * scale,
                        Y: pt.Y + 3.8 * scale,
                    },
                    Vector2 {
                        X: pt.X + 5.4 * scale,
                        Y: pt.Y + 0.4 * scale,
                    },
                );
                s.EndFigure(D2D1_FIGURE_END_OPEN);
                s.Close()?;
                dc.DrawGeometry(&w, ink, 2.3 * scale, round);
            }
            Mood::Giggle => {
                let laugh = factory.CreatePathGeometry()?;
                let s = laugh.Open()?;
                let p0 = Vector2 {
                    X: pt.X - 7.2 * scale,
                    Y: pt.Y - 1.2 * scale,
                };
                let p1 = Vector2 {
                    X: pt.X + 7.2 * scale,
                    Y: pt.Y - 1.2 * scale,
                };
                s.BeginFigure(p0, D2D1_FIGURE_BEGIN_FILLED);
                s.AddLine(p1);
                add_quad(
                    &s,
                    p1,
                    Vector2 {
                        X: pt.X,
                        Y: pt.Y + 10.2 * scale,
                    },
                    p0,
                );
                s.EndFigure(D2D1_FIGURE_END_CLOSED);
                s.Close()?;
                dc.FillGeometry(&laugh, ink, None);
            }
            Mood::Surprised => {
                dc.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: Vector2 {
                            X: pt.X,
                            Y: pt.Y + 1.6 * scale,
                        },
                        radiusX: 3.4 * scale,
                        radiusY: 4.1 * scale,
                    },
                    ink,
                );
            }
            Mood::Sleepy => {
                dc.DrawEllipse(
                    &D2D1_ELLIPSE {
                        point: Vector2 {
                            X: pt.X,
                            Y: pt.Y + 1.8 * scale,
                        },
                        radiusX: 2.8 * scale,
                        radiusY: 3.3 * scale,
                    },
                    ink,
                    2.3 * scale,
                    round,
                );
            }
            Mood::Idle => {
                let smile = factory.CreatePathGeometry()?;
                let s = smile.Open()?;
                let p0 = Vector2 {
                    X: pt.X - 6.4 * scale,
                    Y: pt.Y - 0.4 * scale,
                };
                s.BeginFigure(p0, D2D1_FIGURE_BEGIN_HOLLOW);
                add_quad(
                    &s,
                    p0,
                    Vector2 {
                        X: pt.X,
                        Y: pt.Y + 5.2 * scale,
                    },
                    Vector2 {
                        X: pt.X + 6.4 * scale,
                        Y: pt.Y - 1.2 * scale,
                    },
                );
                s.EndFigure(D2D1_FIGURE_END_OPEN);
                s.Close()?;
                dc.DrawGeometry(&smile, ink, 3.2 * scale, round);
            }
        }
        dc.SetTransform(base);
    }
    Ok(())
}
