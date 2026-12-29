use crate::render::GlassRenderer;
use windows::core::Result;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_BEZIER_SEGMENT, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED,
    D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_OPEN,
    D2D1_FILL_MODE_ALTERNATE, D2D_POINT_2F, D2D_SIZE_F,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ARC_SEGMENT, D2D1_ARC_SIZE_LARGE, D2D1_ARC_SIZE_SMALL, D2D1_ELLIPSE,
    D2D1_SWEEP_DIRECTION_CLOCKWISE,
};

pub fn draw_kaze_logo(
    renderer: &GlassRenderer,
    cx: f32,
    cy: f32,
    color: D2D1_COLOR_F,
) -> Result<()> {
    draw_kaze_logo_scaled(renderer, cx, cy, 1.0, color, false)
}

pub fn draw_kaze_christmas_logo(
    renderer: &GlassRenderer,
    cx: f32,
    cy: f32,
    color: D2D1_COLOR_F,
) -> Result<()> {
    draw_kaze_logo_scaled(renderer, cx, cy, 1.0, color, true)
}

pub fn draw_kaze_logo_scaled(
    renderer: &GlassRenderer,
    cx: f32,
    cy: f32,
    zoom: f32,
    color: D2D1_COLOR_F,
    seasonal: bool,
) -> Result<()> {
    // Trace the mark in assets/kaze.png in source-image coordinates.
    const OUTLINE: &[[(f32, f32); 3]] = &[
        [(737.0, 249.0), (794.0, 330.0), (890.0, 375.0)],
        [(969.0, 413.0), (1049.0, 403.0), (1069.0, 457.0)],
        [(1090.0, 509.0), (1021.0, 552.0), (1008.0, 614.0)],
        [(996.0, 668.0), (1017.0, 716.0), (988.0, 739.0)],
        [(969.0, 755.0), (937.0, 752.0), (912.0, 735.0)],
        [(856.0, 698.0), (833.0, 632.0), (782.0, 615.0)],
        [(683.0, 579.0), (617.0, 699.0), (522.0, 729.0)],
        [(486.0, 741.0), (459.0, 739.0), (459.0, 710.0)],
        [(459.0, 651.0), (555.0, 591.0), (589.0, 528.0)],
        [(626.0, 460.0), (579.0, 399.0), (574.0, 332.0)],
        [(570.0, 280.0), (600.0, 249.0), (646.0, 249.0)],
    ];
    const CUTOUT: &[[(f32, f32); 3]] = &[
        [(801.0, 351.0), (824.0, 407.0), (892.0, 441.0)],
        [(931.0, 461.0), (977.0, 473.0), (972.0, 495.0)],
        [(967.0, 519.0), (909.0, 518.0), (850.0, 527.0)],
        [(708.0, 547.0), (636.0, 637.0), (572.0, 666.0)],
        [(544.0, 678.0), (533.0, 666.0), (544.0, 639.0)],
        [(559.0, 600.0), (613.0, 552.0), (647.0, 501.0)],
        [(679.0, 452.0), (678.0, 412.0), (695.0, 383.0)],
        [(707.0, 362.0), (725.0, 351.0), (746.0, 351.0)],
    ];
    let scale = (16.5 / 614.0) * zoom;
    let point = |(x, y): (f32, f32)| D2D_POINT_2F {
        x: cx + (x - 766.0) * scale,
        y: cy + (y - 499.0) * scale,
    };
    unsafe {
        let geom = renderer.d2d_factory.CreatePathGeometry()?;
        let sink = geom.Open()?;
        sink.SetFillMode(D2D1_FILL_MODE_ALTERNATE);
        for (start, curves) in [((646.0, 249.0), OUTLINE), ((746.0, 351.0), CUTOUT)] {
            sink.BeginFigure(point(start), D2D1_FIGURE_BEGIN_FILLED);
            for &[control1, control2, end] in curves {
                sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                    point1: point(control1),
                    point2: point(control2),
                    point3: point(end),
                });
            }
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        }
        sink.Close()?;
        renderer
            .rt
            .FillGeometry(&geom, &renderer.solid_brush(color)?, None);

        if seasonal {
            let a = color.a.clamp(0.0, 1.0);
            // Red Santa hat tucked onto the upper-left ear of the Kaze mark.
            let hat_geom = renderer.d2d_factory.CreatePathGeometry()?;
            let hs = hat_geom.Open()?;
            hs.BeginFigure(point((580.0, 272.0)), D2D1_FIGURE_BEGIN_FILLED);
            hs.AddBezier(&D2D1_BEZIER_SEGMENT {
                point1: point((578.0, 178.0)),
                point2: point((645.0, 145.0)),
                point3: point((710.0, 212.0)),
            });
            hs.AddBezier(&D2D1_BEZIER_SEGMENT {
                point1: point((718.0, 224.0)),
                point2: point((728.0, 244.0)),
                point3: point((730.0, 256.0)),
            });
            hs.AddLine(point((580.0, 315.0)));
            hs.AddBezier(&D2D1_BEZIER_SEGMENT {
                point1: point((552.0, 290.0)),
                point2: point((525.0, 260.0)),
                point3: point((500.0, 304.0)),
            });
            hs.AddBezier(&D2D1_BEZIER_SEGMENT {
                point1: point((522.0, 215.0)),
                point2: point((555.0, 200.0)),
                point3: point((580.0, 272.0)),
            });
            hs.EndFigure(D2D1_FIGURE_END_CLOSED);
            hs.Close()?;
            let hat_red = renderer.solid_brush(D2D1_COLOR_F {
                r: 0.86,
                g: 0.17,
                b: 0.18,
                a,
            })?;
            renderer.rt.FillGeometry(&hat_geom, &hat_red, None);

            // Soft white brim along the hat base.
            let brim_brush = renderer.solid_brush(D2D1_COLOR_F {
                r: 0.96,
                g: 0.95,
                b: 0.92,
                a,
            })?;
            renderer.rt.DrawLine(
                point((575.0, 308.0)),
                point((728.0, 250.0)),
                &brim_brush,
                (62.0 * scale).max(1.8),
                Some(&renderer.round_stroke),
            );

            // White pom-pom at the drooping left tip.
            let pom = point((495.0, 312.0));
            let pom_r = (34.0 * scale).max(1.1);
            renderer.rt.FillEllipse(
                &D2D1_ELLIPSE {
                    point: pom,
                    radiusX: pom_r,
                    radiusY: pom_r,
                },
                &brim_brush,
            );

            // Subtle cord and 5 tiny string lights along the top ridge.
            let cord_brush = renderer.solid_brush(D2D1_COLOR_F {
                r: 0.16,
                g: 0.10,
                b: 0.08,
                a: a * 0.78,
            })?;
            let cord = renderer.d2d_factory.CreatePathGeometry()?;
            let cs = cord.Open()?;
            cs.BeginFigure(
                point((742.0, 258.0)),
                D2D1_FIGURE_BEGIN_HOLLOW,
            );
            cs.AddBezier(&D2D1_BEZIER_SEGMENT {
                point1: point((828.0, 326.0)),
                point2: point((942.0, 382.0)),
                point3: point((1058.0, 424.0)),
            });
            cs.EndFigure(D2D1_FIGURE_END_OPEN);
            cs.Close()?;
            renderer
                .rt
                .DrawGeometry(&cord, &cord_brush, (16.0 * scale).max(0.6), None);

            let bulb_r = (20.0 * scale).max(0.85);
            let bulbs: [((f32, f32), (f32, f32, f32)); 5] = [
                ((796.0, 312.0), (0.96, 0.68, 0.24)), // amber
                ((858.0, 352.0), (0.90, 0.24, 0.24)), // red
                ((922.0, 386.0), (0.22, 0.68, 0.42)), // green
                ((984.0, 412.0), (0.96, 0.68, 0.24)), // amber
                ((1042.0, 434.0), (0.90, 0.24, 0.24)), // red
            ];
            for ((bx, by), (r, g, b)) in bulbs {
                let b_brush = renderer.solid_brush(D2D1_COLOR_F { r, g, b, a })?;
                renderer.rt.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: point((bx, by)),
                        radiusX: bulb_r,
                        radiusY: bulb_r * 1.18,
                    },
                    &b_brush,
                );
            }
        }
    }
    Ok(())
}



pub fn draw_wifi(renderer: &GlassRenderer, cx: f32, cy: f32, color: D2D1_COLOR_F) -> Result<()> {
    unsafe {
        let brush = renderer.solid_brush(color)?;
        let stroke = 1.5f32;
        let dot_r = 1.4f32;
        let outer_r = 10.0f32;
        // Share one origin for the dot and all three concentric arcs, centered vertically around cy.
        let origin_y = cy + (outer_r + stroke * 0.5 - dot_r) * 0.5;
        let k = std::f32::consts::FRAC_1_SQRT_2;

        for r in [4.0f32, 7.0, outer_r] {
            let geom = renderer.d2d_factory.CreatePathGeometry()?;
            let sink = geom.Open()?;
            let dx = r * k;
            let y_end = origin_y - r * k;
            sink.BeginFigure(
                D2D_POINT_2F {
                    x: cx - dx,
                    y: y_end,
                },
                D2D1_FIGURE_BEGIN_HOLLOW,
            );
            sink.AddArc(&D2D1_ARC_SEGMENT {
                point: D2D_POINT_2F {
                    x: cx + dx,
                    y: y_end,
                },
                size: D2D_SIZE_F {
                    width: r,
                    height: r,
                },
                rotationAngle: 0.0,
                sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                arcSize: D2D1_ARC_SIZE_SMALL,
            });
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
            sink.Close()?;
            renderer.rt.DrawGeometry(&geom, &brush, stroke, Some(&renderer.round_stroke));
        }
        renderer.rt.FillEllipse(
            &D2D1_ELLIPSE {
                point: D2D_POINT_2F {
                    x: cx,
                    y: origin_y,
                },
                radiusX: dot_r,
                radiusY: dot_r,
            },
            &brush,
        );
    }
    Ok(())
}



pub fn draw_bluetooth(renderer: &GlassRenderer, cx: f32, cy: f32, color: D2D1_COLOR_F) -> Result<()> {
    unsafe {
        let brush = renderer.solid_brush(color)?;
        let h = 6.5;
        let w = 3.8;
        let p_top = D2D_POINT_2F { x: cx, y: cy - h };
        let p_bot = D2D_POINT_2F { x: cx, y: cy + h };
        let p_tr = D2D_POINT_2F {
            x: cx + w,
            y: cy - h * 0.45,
        };
        let p_br = D2D_POINT_2F {
            x: cx + w,
            y: cy + h * 0.45,
        };
        let p_tl = D2D_POINT_2F {
            x: cx - w,
            y: cy - h * 0.42,
        };
        let p_bl = D2D_POINT_2F {
            x: cx - w,
            y: cy + h * 0.42,
        };
        renderer.rt.DrawLine(p_top, p_bot, &brush, 1.4, Some(&renderer.round_stroke));
        renderer.rt.DrawLine(p_top, p_tr, &brush, 1.4, Some(&renderer.round_stroke));
        renderer.rt.DrawLine(p_tr, p_bl, &brush, 1.4, Some(&renderer.round_stroke));
        renderer.rt.DrawLine(p_bot, p_br, &brush, 1.4, Some(&renderer.round_stroke));
        renderer.rt.DrawLine(p_br, p_tl, &brush, 1.4, Some(&renderer.round_stroke));
    }
    Ok(())
}



pub fn draw_speaker(
    renderer: &GlassRenderer,
    cx: f32,
    cy: f32,
    muted: bool,
    color: D2D1_COLOR_F,
) -> Result<()> {
    draw_speaker_inner(renderer, cx, cy, muted, None, color)
}

/// Speaker icon whose sound waves react to a normalized volume level (0.0..=1.0):
/// 0% or muted shows X, then 1 → 2 → 3 concentric waves ease in around 0%, 33%, and 67%.
pub fn draw_speaker_level(
    renderer: &GlassRenderer,
    cx: f32,
    cy: f32,
    muted: bool,
    level: f32,
    color: D2D1_COLOR_F,
) -> Result<()> {
    draw_speaker_inner(renderer, cx, cy, muted, Some(level.clamp(0.0, 1.0)), color)
}

fn draw_speaker_inner(
    renderer: &GlassRenderer,
    cx: f32,
    cy: f32,
    muted: bool,
    level: Option<f32>,
    color: D2D1_COLOR_F,
) -> Result<()> {
    let shift = if level.is_some() { -0.8f32 } else { 0.0f32 };
    let is_muted = muted || matches!(level, Some(v) if v <= 0.004);
    let smoothstep = |edge0: f32, edge1: f32, x: f32| -> f32 {
        let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    unsafe {
        let brush = renderer.solid_brush(color)?;
        let geom = renderer.d2d_factory.CreatePathGeometry()?;
        let sink = geom.Open()?;
        sink.BeginFigure(
            D2D_POINT_2F {
                x: cx + shift - 5.5,
                y: cy - 2.4,
            },
            D2D1_FIGURE_BEGIN_FILLED,
        );
        sink.AddLine(D2D_POINT_2F {
            x: cx + shift - 2.5,
            y: cy - 2.4,
        });
        sink.AddLine(D2D_POINT_2F {
            x: cx + shift + 1.0,
            y: cy - 5.5,
        });
        sink.AddLine(D2D_POINT_2F {
            x: cx + shift + 1.0,
            y: cy + 5.5,
        });
        sink.AddLine(D2D_POINT_2F {
            x: cx + shift - 2.5,
            y: cy + 2.4,
        });
        sink.AddLine(D2D_POINT_2F {
            x: cx + shift - 5.5,
            y: cy + 2.4,
        });
        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        sink.Close()?;
        renderer.rt.FillGeometry(&geom, &brush, None);

        if is_muted {
            renderer.rt.DrawLine(
                D2D_POINT_2F {
                    x: cx + shift + 3.0,
                    y: cy - 3.0,
                },
                D2D_POINT_2F {
                    x: cx + shift + 7.5,
                    y: cy + 3.0,
                },
                &brush,
                1.5,
                Some(&renderer.round_stroke),
            );
            renderer.rt.DrawLine(
                D2D_POINT_2F {
                    x: cx + shift + 7.5,
                    y: cy - 3.0,
                },
                D2D_POINT_2F {
                    x: cx + shift + 3.0,
                    y: cy + 3.0,
                },
                &brush,
                1.5,
                Some(&renderer.round_stroke),
            );
        } else if let Some(lvl) = level {
            // Three concentric waves centered behind the cone front edge.
            let origin_x = cx + shift + 0.4;
            let half_angle = 0.88f32; // ~50°
            let (sin_a, cos_a) = half_angle.sin_cos();
            let waves: [(f32, f32, f32); 3] = [
                (2.9, 0.004, 0.10), // 1st wave: low volume (>0%)
                (5.1, 0.30, 0.42),  // 2nd wave: medium volume (~33%)
                (7.3, 0.62, 0.74),  // 3rd wave: high volume (~67%)
            ];
            for (target_r, e0, e1) in waves {
                let w = smoothstep(e0, e1, lvl);
                if w <= 0.005 {
                    continue;
                }
                let r = target_r - 0.55 * (1.0 - w);
                let mut wc = color;
                wc.a *= w;
                let wbrush = renderer.solid_brush(wc)?;
                let arc = renderer.d2d_factory.CreatePathGeometry()?;
                let s = arc.Open()?;
                s.BeginFigure(
                    D2D_POINT_2F {
                        x: origin_x + r * cos_a,
                        y: cy - r * sin_a,
                    },
                    D2D1_FIGURE_BEGIN_HOLLOW,
                );
                s.AddArc(&D2D1_ARC_SEGMENT {
                    point: D2D_POINT_2F {
                        x: origin_x + r * cos_a,
                        y: cy + r * sin_a,
                    },
                    size: D2D_SIZE_F {
                        width: r,
                        height: r,
                    },
                    rotationAngle: 0.0,
                    sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                    arcSize: D2D1_ARC_SIZE_SMALL,
                });
                s.EndFigure(D2D1_FIGURE_END_OPEN);
                s.Close()?;
                renderer
                    .rt
                    .DrawGeometry(&arc, &wbrush, 1.35, Some(&renderer.round_stroke));
            }
        } else {
            for r in [3.5f32, 6.2] {
                let arc = renderer.d2d_factory.CreatePathGeometry()?;
                let s = arc.Open()?;
                s.BeginFigure(
                    D2D_POINT_2F {
                        x: cx + 1.8 + r * 0.45,
                        y: cy - r * 0.78,
                    },
                    D2D1_FIGURE_BEGIN_HOLLOW,
                );
                s.AddArc(&D2D1_ARC_SEGMENT {
                    point: D2D_POINT_2F {
                        x: cx + 1.8 + r * 0.45,
                        y: cy + r * 0.78,
                    },
                    size: D2D_SIZE_F {
                        width: r,
                        height: r,
                    },
                    rotationAngle: 0.0,
                    sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                    arcSize: D2D1_ARC_SIZE_SMALL,
                });
                s.EndFigure(D2D1_FIGURE_END_OPEN);
                s.Close()?;
                renderer.rt.DrawGeometry(&arc, &brush, 1.4, Some(&renderer.round_stroke));
            }
        }
    }
    Ok(())
}



pub fn draw_sun(renderer: &GlassRenderer, cx: f32, cy: f32, color: D2D1_COLOR_F) -> Result<()> {
    unsafe {
        let brush = renderer.solid_brush(color)?;
        renderer.rt.DrawEllipse(
            &D2D1_ELLIPSE {
                point: D2D_POINT_2F { x: cx, y: cy },
                radiusX: 3.4,
                radiusY: 3.4,
            },
            &brush,
            1.4,
            None,
        );
        for i in 0..8 {
            let a = (i as f32) * std::f32::consts::FRAC_PI_4;
            let (s, c) = a.sin_cos();
            renderer.rt.DrawLine(
                D2D_POINT_2F {
                    x: cx + c * 5.2,
                    y: cy + s * 5.2,
                },
                D2D_POINT_2F {
                    x: cx + c * 7.1,
                    y: cy + s * 7.1,
                },
                &brush,
                1.35,
                Some(&renderer.round_stroke),
            );
        }
    }
    Ok(())
}



/// Sun icon whose ray length and gentle rotation track a normalized brightness level (0.0..=1.0).
pub fn draw_sun_level(
    renderer: &GlassRenderer,
    cx: f32,
    cy: f32,
    level: f32,
    color: D2D1_COLOR_F,
) -> Result<()> {
    let lvl = level.clamp(0.0, 1.0);
    let core_r = 3.1 + 0.4 * lvl;
    let inner_r = 4.9 + 0.2 * lvl;
    let outer_r = 5.5 + 2.6 * lvl;
    let rot = lvl * std::f32::consts::FRAC_PI_4;
    unsafe {
        let brush = renderer.solid_brush(color)?;
        renderer.rt.DrawEllipse(
            &D2D1_ELLIPSE {
                point: D2D_POINT_2F { x: cx, y: cy },
                radiusX: core_r,
                radiusY: core_r,
            },
            &brush,
            1.4,
            None,
        );
        for i in 0..8 {
            let a = (i as f32) * std::f32::consts::FRAC_PI_4 + rot;
            let (s, c) = a.sin_cos();
            renderer.rt.DrawLine(
                D2D_POINT_2F {
                    x: cx + c * inner_r,
                    y: cy + s * inner_r,
                },
                D2D_POINT_2F {
                    x: cx + c * outer_r,
                    y: cy + s * outer_r,
                },
                &brush,
                1.35,
                Some(&renderer.round_stroke),
            );
        }
    }
    Ok(())
}



pub fn draw_moon(renderer: &GlassRenderer, cx: f32, cy: f32, color: D2D1_COLOR_F) -> Result<()> {
    unsafe {
        let brush = renderer.solid_brush(color)?;
        let r = 6.2;
        let geom = renderer.d2d_factory.CreatePathGeometry()?;
        let sink = geom.Open()?;
        sink.BeginFigure(
            D2D_POINT_2F {
                x: cx + 1.5,
                y: cy - r,
            },
            D2D1_FIGURE_BEGIN_HOLLOW,
        );
        sink.AddArc(&D2D1_ARC_SEGMENT {
            point: D2D_POINT_2F {
                x: cx + 5.2,
                y: cy + 3.2,
            },
            size: D2D_SIZE_F {
                width: r,
                height: r,
            },
            rotationAngle: 0.0,
            sweepDirection: windows::Win32::Graphics::Direct2D::D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE,
            arcSize: windows::Win32::Graphics::Direct2D::D2D1_ARC_SIZE_LARGE,
        });
        sink.AddArc(&D2D1_ARC_SEGMENT {
            point: D2D_POINT_2F {
                x: cx + 1.5,
                y: cy - r,
            },
            size: D2D_SIZE_F {
                width: r * 0.85,
                height: r * 0.85,
            },
            rotationAngle: 0.0,
            sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
            arcSize: D2D1_ARC_SIZE_SMALL,
        });
        sink.EndFigure(D2D1_FIGURE_END_OPEN);
        sink.Close()?;
        renderer.rt.DrawGeometry(&geom, &brush, 1.5, None);
    }
    Ok(())
}



pub fn draw_contrast(renderer: &GlassRenderer, cx: f32, cy: f32, color: D2D1_COLOR_F) -> Result<()> {
    unsafe {
        let brush = renderer.solid_brush(color)?;
        let r = 6.2;
        renderer.rt.DrawEllipse(
            &D2D1_ELLIPSE {
                point: D2D_POINT_2F { x: cx, y: cy },
                radiusX: r,
                radiusY: r,
            },
            &brush,
            1.45,
            None,
        );
        let geom = renderer.d2d_factory.CreatePathGeometry()?;
        let sink = geom.Open()?;
        sink.BeginFigure(D2D_POINT_2F { x: cx, y: cy - r }, D2D1_FIGURE_BEGIN_FILLED);
        sink.AddArc(&D2D1_ARC_SEGMENT {
            point: D2D_POINT_2F { x: cx, y: cy + r },
            size: D2D_SIZE_F {
                width: r,
                height: r,
            },
            rotationAngle: 0.0,
            sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
            arcSize: D2D1_ARC_SIZE_SMALL,
        });
        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        sink.Close()?;
        renderer.rt.FillGeometry(&geom, &brush, None);
    }
    Ok(())
}



pub fn draw_bolt(renderer: &GlassRenderer, cx: f32, cy: f32, color: D2D1_COLOR_F) -> Result<()> {
    unsafe {
        let brush = renderer.solid_brush(color)?;
        let geom = renderer.d2d_factory.CreatePathGeometry()?;
        let sink = geom.Open()?;
        sink.BeginFigure(
            D2D_POINT_2F {
                x: cx + 1.2,
                y: cy - 6.5,
            },
            D2D1_FIGURE_BEGIN_FILLED,
        );
        sink.AddLine(D2D_POINT_2F {
            x: cx - 4.2,
            y: cy + 0.6,
        });
        sink.AddLine(D2D_POINT_2F {
            x: cx - 0.3,
            y: cy + 0.6,
        });
        sink.AddLine(D2D_POINT_2F {
            x: cx - 1.5,
            y: cy + 6.5,
        });
        sink.AddLine(D2D_POINT_2F {
            x: cx + 4.2,
            y: cy - 0.8,
        });
        sink.AddLine(D2D_POINT_2F {
            x: cx + 0.3,
            y: cy - 0.8,
        });
        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        sink.Close()?;
        renderer.rt.FillGeometry(&geom, &brush, None);
    }
    Ok(())
}



pub fn draw_play(renderer: &GlassRenderer, cx: f32, cy: f32, r: f32, color: D2D1_COLOR_F) -> Result<()> {
    unsafe {
        let brush = renderer.solid_brush(color)?;
        let geom = renderer.d2d_factory.CreatePathGeometry()?;
        let sink = geom.Open()?;
        sink.BeginFigure(
            D2D_POINT_2F {
                x: cx - r * 0.65,
                y: cy - r,
            },
            D2D1_FIGURE_BEGIN_FILLED,
        );
        sink.AddLine(D2D_POINT_2F {
            x: cx + r,
            y: cy,
        });
        sink.AddLine(D2D_POINT_2F {
            x: cx - r * 0.65,
            y: cy + r,
        });
        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        sink.Close()?;
        renderer.rt.FillGeometry(&geom, &brush, None);
    }
    Ok(())
}



pub fn draw_pause(renderer: &GlassRenderer, cx: f32, cy: f32, r: f32, color: D2D1_COLOR_F) -> Result<()> {
    unsafe {
        let brush = renderer.solid_brush(color)?;
        let bar_w = (r * 0.42).max(2.0);
        let gap = (r * 0.34).max(1.5);
        renderer.rt.FillRectangle(
            &windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F {
                left: cx - gap - bar_w,
                top: cy - r,
                right: cx - gap,
                bottom: cy + r,
            },
            &brush,
        );
        renderer.rt.FillRectangle(
            &windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F {
                left: cx + gap,
                top: cy - r,
                right: cx + gap + bar_w,
                bottom: cy + r,
            },
            &brush,
        );
    }
    Ok(())
}



pub fn draw_skip(
    renderer: &GlassRenderer,
    cx: f32,
    cy: f32,
    next: bool,
    color: D2D1_COLOR_F,
) -> Result<()> {
    unsafe {
        let brush = renderer.solid_brush(color)?;
        let dir = if next { 1.0f32 } else { -1.0f32 };
        let geom = renderer.d2d_factory.CreatePathGeometry()?;
        let sink = geom.Open()?;
        sink.BeginFigure(
            D2D_POINT_2F {
                x: cx - 4.2 * dir,
                y: cy - 4.5,
            },
            D2D1_FIGURE_BEGIN_FILLED,
        );
        sink.AddLine(D2D_POINT_2F {
            x: cx + 2.8 * dir,
            y: cy,
        });
        sink.AddLine(D2D_POINT_2F {
            x: cx - 4.2 * dir,
            y: cy + 4.5,
        });
        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        sink.Close()?;
        renderer.rt.FillGeometry(&geom, &brush, None);

        let bar_x = cx + 3.8 * dir;
        renderer.rt.DrawLine(
            D2D_POINT_2F {
                x: bar_x,
                y: cy - 4.5,
            },
            D2D_POINT_2F {
                x: bar_x,
                y: cy + 4.5,
            },
            &brush,
            1.6,
            Some(&renderer.round_stroke),
        );
    }
    Ok(())
}



pub fn draw_music_note(renderer: &GlassRenderer, cx: f32, cy: f32, color: D2D1_COLOR_F) -> Result<()> {
    unsafe {
        let brush = renderer.solid_brush(color)?;
        renderer.rt.FillEllipse(
            &D2D1_ELLIPSE {
                point: D2D_POINT_2F {
                    x: cx - 2.2,
                    y: cy + 3.5,
                },
                radiusX: 2.6,
                radiusY: 2.0,
            },
            &brush,
        );
        renderer.rt.DrawLine(
            D2D_POINT_2F {
                x: cx + 0.1,
                y: cy + 3.2,
            },
            D2D_POINT_2F {
                x: cx + 0.1,
                y: cy - 5.2,
            },
            &brush,
            1.6,
            Some(&renderer.round_stroke),
        );
        renderer.rt.DrawLine(
            D2D_POINT_2F {
                x: cx + 0.1,
                y: cy - 5.2,
            },
            D2D_POINT_2F {
                x: cx + 4.5,
                y: cy - 3.4,
            },
            &brush,
            1.8,
            Some(&renderer.round_stroke),
        );
    }
    Ok(())
}



pub fn draw_chevron_h(
    renderer: &GlassRenderer,
    cx: f32,
    cy: f32,
    right: bool,
    size: f32,
    color: D2D1_COLOR_F,
) -> Result<()> {
    unsafe {
        let brush = renderer.solid_brush(color)?;
        let dir = if right { 1.0 } else { -1.0 };
        let top = D2D_POINT_2F {
            x: cx - size * 0.45 * dir,
            y: cy - size,
        };
        let tip = D2D_POINT_2F {
            x: cx + size * 0.45 * dir,
            y: cy,
        };
        let bot = D2D_POINT_2F {
            x: cx - size * 0.45 * dir,
            y: cy + size,
        };
        renderer.rt.DrawLine(top, tip, &brush, 1.5, Some(&renderer.round_stroke));
        renderer.rt.DrawLine(tip, bot, &brush, 1.5, Some(&renderer.round_stroke));
    }
    Ok(())
}



pub fn draw_mic(
    renderer: &GlassRenderer,
    cx: f32,
    cy: f32,
    muted: bool,
    color: D2D1_COLOR_F,
) -> Result<()> {
    unsafe {
        let brush = renderer.solid_brush(color)?;
        // Capsule body
        let cap = windows::Win32::Graphics::Direct2D::D2D1_ROUNDED_RECT {
            rect: windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F {
                left: cx - 2.3,
                top: cy - 6.0,
                right: cx + 2.3,
                bottom: cy + 1.5,
            },
            radiusX: 2.3,
            radiusY: 2.3,
        };
        renderer.rt.FillRoundedRectangle(&cap, &brush);

        // U-cradle arc around bottom of capsule
        let arc = renderer.d2d_factory.CreatePathGeometry()?;
        let s = arc.Open()?;
        s.BeginFigure(
            D2D_POINT_2F {
                x: cx - 4.4,
                y: cy - 0.8,
            },
            D2D1_FIGURE_BEGIN_HOLLOW,
        );
        s.AddArc(&D2D1_ARC_SEGMENT {
            point: D2D_POINT_2F {
                x: cx + 4.4,
                y: cy - 0.8,
            },
            size: D2D_SIZE_F {
                width: 4.4,
                height: 4.6,
            },
            rotationAngle: 0.0,
            sweepDirection: windows::Win32::Graphics::Direct2D::D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE,
            arcSize: D2D1_ARC_SIZE_SMALL,
        });
        s.EndFigure(D2D1_FIGURE_END_OPEN);
        s.Close()?;
        renderer.rt.DrawGeometry(&arc, &brush, 1.35, Some(&renderer.round_stroke));

        // Stem & base
        renderer.rt.DrawLine(
            D2D_POINT_2F { x: cx, y: cy + 3.8 },
            D2D_POINT_2F { x: cx, y: cy + 6.2 },
            &brush,
            1.35,
            Some(&renderer.round_stroke),
        );
        renderer.rt.DrawLine(
            D2D_POINT_2F {
                x: cx - 2.6,
                y: cy + 6.2,
            },
            D2D_POINT_2F {
                x: cx + 2.6,
                y: cy + 6.2,
            },
            &brush,
            1.35,
            Some(&renderer.round_stroke),
        );

        if muted {
            renderer.rt.DrawLine(
                D2D_POINT_2F {
                    x: cx - 5.2,
                    y: cy + 5.2,
                },
                D2D_POINT_2F {
                    x: cx + 5.2,
                    y: cy - 5.2,
                },
                &brush,
                1.6,
                Some(&renderer.round_stroke),
            );
        }
    }
    Ok(())
}



pub fn draw_lock(renderer: &GlassRenderer, cx: f32, cy: f32, color: D2D1_COLOR_F) -> Result<()> {
    unsafe {
        let brush = renderer.solid_brush(color)?;
        // Padlock body
        let body = windows::Win32::Graphics::Direct2D::D2D1_ROUNDED_RECT {
            rect: windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F {
                left: cx - 5.2,
                top: cy - 0.8,
                right: cx + 5.2,
                bottom: cy + 6.5,
            },
            radiusX: 2.0,
            radiusY: 2.0,
        };
        renderer.rt.FillRoundedRectangle(&body, &brush);

        // Shackle arc
        let arc = renderer.d2d_factory.CreatePathGeometry()?;
        let s = arc.Open()?;
        s.BeginFigure(
            D2D_POINT_2F {
                x: cx - 3.2,
                y: cy - 0.6,
            },
            D2D1_FIGURE_BEGIN_HOLLOW,
        );
        s.AddLine(D2D_POINT_2F {
            x: cx - 3.2,
            y: cy - 3.4,
        });
        s.AddArc(&D2D1_ARC_SEGMENT {
            point: D2D_POINT_2F {
                x: cx + 3.2,
                y: cy - 3.4,
            },
            size: D2D_SIZE_F {
                width: 3.2,
                height: 3.2,
            },
            rotationAngle: 0.0,
            sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
            arcSize: D2D1_ARC_SIZE_SMALL,
        });
        s.AddLine(D2D_POINT_2F {
            x: cx + 3.2,
            y: cy - 0.6,
        });
        s.EndFigure(D2D1_FIGURE_END_OPEN);
        s.Close()?;
        renderer.rt.DrawGeometry(&arc, &brush, 1.5, Some(&renderer.round_stroke));
    }
    Ok(())
}



pub fn draw_eye(
    renderer: &GlassRenderer,
    cx: f32,
    cy: f32,
    color: D2D1_COLOR_F,
    crossed_out: bool,
) -> Result<()> {
    unsafe {
        let brush = renderer.solid_brush(color)?;
        let eye = renderer.d2d_factory.CreatePathGeometry()?;
        let sink = eye.Open()?;
        sink.BeginFigure(
            D2D_POINT_2F { x: cx - 7.0, y: cy },
            D2D1_FIGURE_BEGIN_HOLLOW,
        );
        sink.AddArc(&D2D1_ARC_SEGMENT {
            point: D2D_POINT_2F { x: cx + 7.0, y: cy },
            size: D2D_SIZE_F {
                width: 7.0,
                height: 4.5,
            },
            rotationAngle: 0.0,
            sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
            arcSize: D2D1_ARC_SIZE_SMALL,
        });
        sink.AddArc(&D2D1_ARC_SEGMENT {
            point: D2D_POINT_2F { x: cx - 7.0, y: cy },
            size: D2D_SIZE_F {
                width: 7.0,
                height: 4.5,
            },
            rotationAngle: 0.0,
            sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
            arcSize: D2D1_ARC_SIZE_SMALL,
        });
        sink.EndFigure(
            D2D1_FIGURE_END_OPEN,
        );
        sink.Close()?;
        renderer
            .rt
            .DrawGeometry(&eye, &brush, 1.4, Some(&renderer.round_stroke));

        renderer.rt.FillEllipse(
            &D2D1_ELLIPSE {
                point: D2D_POINT_2F { x: cx, y: cy },
                radiusX: 1.7,
                radiusY: 1.7,
            },
            &brush,
        );

        if crossed_out {
            renderer.rt.DrawLine(
                D2D_POINT_2F {
                    x: cx - 7.5,
                    y: cy + 6.5,
                },
                D2D_POINT_2F {
                    x: cx + 7.5,
                    y: cy - 6.5,
                },
                &brush,
                1.5,
                Some(&renderer.round_stroke),
            );
        }
    }
    Ok(())
}



pub fn draw_restart(renderer: &GlassRenderer, cx: f32, cy: f32, color: D2D1_COLOR_F) -> Result<()> {
    unsafe {
        let brush = renderer.solid_brush(color)?;
        let r = 5.8;
        let arc = renderer.d2d_factory.CreatePathGeometry()?;
        let s = arc.Open()?;
        s.BeginFigure(
            D2D_POINT_2F {
                x: cx + r * 0.72,
                y: cy - r * 0.68,
            },
            D2D1_FIGURE_BEGIN_HOLLOW,
        );
        s.AddArc(&D2D1_ARC_SEGMENT {
            point: D2D_POINT_2F {
                x: cx + r,
                y: cy + 0.5,
            },
            size: D2D_SIZE_F {
                width: r,
                height: r,
            },
            rotationAngle: 0.0,
            sweepDirection: windows::Win32::Graphics::Direct2D::D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE,
            arcSize: D2D1_ARC_SIZE_LARGE,
        });
        s.EndFigure(D2D1_FIGURE_END_OPEN);
        s.Close()?;
        renderer.rt.DrawGeometry(&arc, &brush, 1.5, Some(&renderer.round_stroke));

        // Arrowhead near top-right
        let tip = D2D_POINT_2F {
            x: cx + r * 0.72 + 1.0,
            y: cy - r * 0.68 + 0.8,
        };
        renderer.rt.DrawLine(
            tip,
            D2D_POINT_2F {
                x: tip.x - 3.8,
                y: tip.y - 0.5,
            },
            &brush,
            1.45,
            Some(&renderer.round_stroke),
        );
        renderer.rt.DrawLine(
            tip,
            D2D_POINT_2F {
                x: tip.x - 0.5,
                y: tip.y - 3.8,
            },
            &brush,
            1.45,
            Some(&renderer.round_stroke),
        );
    }
    Ok(())
}



pub fn draw_power_symbol(
    renderer: &GlassRenderer,
    cx: f32,
    cy: f32,
    color: D2D1_COLOR_F,
) -> Result<()> {
    unsafe {
        let brush = renderer.solid_brush(color)?;
        let r = 5.8;
        let arc = renderer.d2d_factory.CreatePathGeometry()?;
        let s = arc.Open()?;
        s.BeginFigure(
            D2D_POINT_2F {
                x: cx + r * 0.52,
                y: cy - r * 0.84,
            },
            D2D1_FIGURE_BEGIN_HOLLOW,
        );
        s.AddArc(&D2D1_ARC_SEGMENT {
            point: D2D_POINT_2F {
                x: cx - r * 0.52,
                y: cy - r * 0.84,
            },
            size: D2D_SIZE_F {
                width: r,
                height: r,
            },
            rotationAngle: 0.0,
            sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
            arcSize: D2D1_ARC_SIZE_LARGE,
        });
        s.EndFigure(D2D1_FIGURE_END_OPEN);
        s.Close()?;
        renderer.rt.DrawGeometry(&arc, &brush, 1.55, Some(&renderer.round_stroke));

        renderer.rt.DrawLine(
            D2D_POINT_2F { x: cx, y: cy - 6.8 },
            D2D_POINT_2F { x: cx, y: cy - 0.8 },
            &brush,
            1.65,
            Some(&renderer.round_stroke),
        );
    }
    Ok(())
}



pub fn draw_search(renderer: &GlassRenderer, cx: f32, cy: f32, color: D2D1_COLOR_F) -> Result<()> {
    unsafe {
        let brush = renderer.solid_brush(color)?;
        renderer.rt.DrawEllipse(
            &D2D1_ELLIPSE {
                point: D2D_POINT_2F {
                    x: cx - 1.2,
                    y: cy - 1.2,
                },
                radiusX: 4.2,
                radiusY: 4.2,
            },
            &brush,
            1.4,
            None,
        );
        renderer.rt.DrawLine(
            D2D_POINT_2F {
                x: cx + 1.9,
                y: cy + 1.9,
            },
            D2D_POINT_2F {
                x: cx + 5.2,
                y: cy + 5.2,
            },
            &brush,
            1.5,
            Some(&renderer.round_stroke),
        );
    }
    Ok(())
}



pub fn draw_link(renderer: &GlassRenderer, cx: f32, cy: f32, color: D2D1_COLOR_F) -> Result<()> {
    unsafe {
        let brush = renderer.solid_brush(color)?;
        let left = windows::Win32::Graphics::Direct2D::D2D1_ROUNDED_RECT {
            rect: windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F {
                left: cx - 6.2,
                top: cy - 2.6,
                right: cx + 0.6,
                bottom: cy + 2.6,
            },
            radiusX: 2.5,
            radiusY: 2.5,
        };
        let right = windows::Win32::Graphics::Direct2D::D2D1_ROUNDED_RECT {
            rect: windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F {
                left: cx - 0.6,
                top: cy - 2.6,
                right: cx + 6.2,
                bottom: cy + 2.6,
            },
            radiusX: 2.5,
            radiusY: 2.5,
        };
        renderer.rt.DrawRoundedRectangle(&left, &brush, 1.35, None);
        renderer.rt.DrawRoundedRectangle(&right, &brush, 1.35, None);
    }
    Ok(())
}



pub fn draw_doc_text(
    renderer: &GlassRenderer,
    cx: f32,
    cy: f32,
    color: D2D1_COLOR_F,
) -> Result<()> {
    unsafe {
        let brush = renderer.solid_brush(color)?;
        for (dy, w) in [(-3.6f32, 5.2f32), (0.0, 5.2), (3.6, 3.4)] {
            renderer.rt.DrawLine(
                D2D_POINT_2F {
                    x: cx - 5.2,
                    y: cy + dy,
                },
                D2D_POINT_2F {
                    x: cx - 5.2 + w * 2.0,
                    y: cy + dy,
                },
                &brush,
                1.4,
                Some(&renderer.round_stroke),
            );
        }
    }
    Ok(())
}



pub fn draw_pin(
    renderer: &GlassRenderer,
    cx: f32,
    cy: f32,
    filled: bool,
    color: D2D1_COLOR_F,
) -> Result<()> {
    unsafe {
        let brush = renderer.solid_brush(color)?;
        let head = D2D1_ELLIPSE {
            point: D2D_POINT_2F { x: cx, y: cy - 2.2 },
            radiusX: 2.8,
            radiusY: 2.8,
        };
        if filled {
            renderer.rt.FillEllipse(&head, &brush);
        } else {
            renderer.rt.DrawEllipse(&head, &brush, 1.3, None);
        }
        renderer.rt.DrawLine(
            D2D_POINT_2F { x: cx, y: cy + 0.6 },
            D2D_POINT_2F { x: cx, y: cy + 5.6 },
            &brush,
            1.4,
            Some(&renderer.round_stroke),
        );
    }
    Ok(())
}



pub fn draw_close_x(
    renderer: &GlassRenderer,
    cx: f32,
    cy: f32,
    r: f32,
    color: D2D1_COLOR_F,
) -> Result<()> {
    unsafe {
        let brush = renderer.solid_brush(color)?;
        renderer.rt.DrawLine(
            D2D_POINT_2F {
                x: cx - r,
                y: cy - r,
            },
            D2D_POINT_2F {
                x: cx + r,
                y: cy + r,
            },
            &brush,
            1.4,
            Some(&renderer.round_stroke),
        );
        renderer.rt.DrawLine(
            D2D_POINT_2F {
                x: cx + r,
                y: cy - r,
            },
            D2D_POINT_2F {
                x: cx - r,
                y: cy + r,
            },
            &brush,
            1.4,
            Some(&renderer.round_stroke),
        );
    }
    Ok(())
}



pub fn draw_weather(
    renderer: &GlassRenderer,
    cx: f32,
    cy: f32,
    wmo_code: u16,
    color: D2D1_COLOR_F,
    accent: D2D1_COLOR_F,
) -> Result<()> {
    // 0: clear sun, 1..=2: partly cloudy, >=3: cloud / rain / storm
    if wmo_code == 0 {
        return draw_sun(renderer, cx, cy, accent);
    }
    if wmo_code <= 2 {
        draw_sun(renderer, cx - 3.5, cy - 3.2, accent)?;
    }

    unsafe {
        let brush = renderer.solid_brush(color)?;
        // Crisp minimal cloud silhouette from overlapping ellipses + base pill
        let base = windows::Win32::Graphics::Direct2D::D2D1_ROUNDED_RECT {
            rect: windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F {
                left: cx - 7.5,
                top: cy - 1.2,
                right: cx + 7.5,
                bottom: cy + 4.8,
            },
            radiusX: 3.0,
            radiusY: 3.0,
        };
        renderer.rt.FillRoundedRectangle(&base, &brush);
        renderer.rt.FillEllipse(
            &D2D1_ELLIPSE {
                point: D2D_POINT_2F {
                    x: cx - 1.8,
                    y: cy - 1.8,
                },
                radiusX: 4.0,
                radiusY: 4.0,
            },
            &brush,
        );
        renderer.rt.FillEllipse(
            &D2D1_ELLIPSE {
                point: D2D_POINT_2F {
                    x: cx + 2.8,
                    y: cy - 0.6,
                },
                radiusX: 3.0,
                radiusY: 3.0,
            },
            &brush,
        );

        let is_rain = matches!(wmo_code, 51..=67 | 80..=82 | 95..=99);
        if is_rain {
            let rain_brush = renderer.solid_brush(accent)?;
            for dx in [-3.5f32, 0.0, 3.5] {
                renderer.rt.DrawLine(
                    D2D_POINT_2F {
                        x: cx + dx,
                        y: cy + 6.2,
                    },
                    D2D_POINT_2F {
                        x: cx + dx - 1.2,
                        y: cy + 9.2,
                    },
                    &rain_brush,
                    1.35,
                    Some(&renderer.round_stroke),
                );
            }
        }
    }
    Ok(())
}



pub fn draw_lyrics(renderer: &GlassRenderer, cx: f32, cy: f32, color: D2D1_COLOR_F) -> Result<()> {
    unsafe {
        let brush = renderer.solid_brush(color)?;
        for (dy, x1) in [(-3.4f32, 4.4f32), (0.0, 2.2), (3.4, 3.6)] {
            renderer.rt.DrawLine(
                D2D_POINT_2F {
                    x: cx - 4.4,
                    y: cy + dy,
                },
                D2D_POINT_2F {
                    x: cx + x1,
                    y: cy + dy,
                },
                &brush,
                1.5,
                Some(&renderer.round_stroke),
            );
        }
    }
    Ok(())
}



/// Draws a geometrically centered `-` or `+` symbol around `(cx, cy)`.
pub fn draw_plus_minus(
    renderer: &GlassRenderer,
    cx: f32,
    cy: f32,
    is_plus: bool,
    color: D2D1_COLOR_F,
) -> Result<()> {
    unsafe {
        let brush = renderer.solid_brush(color)?;
        let r = 3.0;
        renderer.rt.DrawLine(
            D2D_POINT_2F { x: cx - r, y: cy },
            D2D_POINT_2F { x: cx + r, y: cy },
            &brush,
            1.35,
            Some(&renderer.round_stroke),
        );
        if is_plus {
            renderer.rt.DrawLine(
                D2D_POINT_2F { x: cx, y: cy - r },
                D2D_POINT_2F { x: cx, y: cy + r },
                &brush,
                1.35,
                Some(&renderer.round_stroke),
            );
        }
    }
    Ok(())
}



/// Draws a layout mode icon for the Lyrics view:
/// - when `is_split` is false (Stacked active), shows the Split preview (left square + right lines);
/// - when `is_split` is true (Split active), shows the Stacked preview (top stage + bottom bar).
pub fn draw_lyrics_layout(
    renderer: &GlassRenderer,
    cx: f32,
    cy: f32,
    is_split: bool,
    color: D2D1_COLOR_F,
) -> Result<()> {
    unsafe {
        let brush = renderer.solid_brush(color)?;
        let outer = windows::Win32::Graphics::Direct2D::D2D1_ROUNDED_RECT {
            rect: windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F {
                left: cx - 5.8,
                top: cy - 4.4,
                right: cx + 5.8,
                bottom: cy + 4.4,
            },
            radiusX: 1.8,
            radiusY: 1.8,
        };
        renderer.rt.DrawRoundedRectangle(&outer, &brush, 1.3, None);

        if is_split {
            // Destination: Stacked (stage above + compact bar below)
            renderer.rt.DrawLine(
                D2D_POINT_2F {
                    x: cx - 5.4,
                    y: cy + 1.5,
                },
                D2D_POINT_2F {
                    x: cx + 5.4,
                    y: cy + 1.5,
                },
                &brush,
                1.2,
                None,
            );
            renderer.rt.DrawLine(
                D2D_POINT_2F {
                    x: cx - 2.6,
                    y: cy - 1.5,
                },
                D2D_POINT_2F {
                    x: cx + 2.6,
                    y: cy - 1.5,
                },
                &brush,
                1.3,
                Some(&renderer.round_stroke),
            );
        } else {
            // Destination: Split (left art pane + right lyric lines)
            let art = windows::Win32::Graphics::Direct2D::D2D1_ROUNDED_RECT {
                rect: windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F {
                    left: cx - 3.9,
                    top: cy - 2.0,
                    right: cx - 0.5,
                    bottom: cy + 2.0,
                },
                radiusX: 0.8,
                radiusY: 0.8,
            };
            renderer.rt.FillRoundedRectangle(&art, &brush);
            for (dy, x1) in [(-1.4f32, 3.8f32), (1.4, 2.7)] {
                renderer.rt.DrawLine(
                    D2D_POINT_2F {
                        x: cx + 1.0,
                        y: cy + dy,
                    },
                    D2D_POINT_2F {
                        x: cx + x1,
                        y: cy + dy,
                    },
                    &brush,
                    1.3,
                    Some(&renderer.round_stroke),
                );
            }
        }
    }
    Ok(())
}

/// Opposing diagonal corner brackets for entering (outward) or exiting (inward) Lyrics fullscreen.
pub fn draw_lyrics_fullscreen(
    renderer: &GlassRenderer,
    cx: f32,
    cy: f32,
    is_fullscreen: bool,
    color: D2D1_COLOR_F,
) -> Result<()> {
    unsafe {
        let brush = renderer.solid_brush(color)?;
        let stroke = Some(&renderer.round_stroke);
        if is_fullscreen {
            // Inward corner brackets (exit fullscreen)
            let p = 1.6;
            let l = 3.2;
            // Top-right bracket pointing down-left toward center
            renderer.rt.DrawLine(
                D2D_POINT_2F { x: cx + p, y: cy - p - l },
                D2D_POINT_2F { x: cx + p, y: cy - p },
                &brush,
                1.35,
                stroke,
            );
            renderer.rt.DrawLine(
                D2D_POINT_2F { x: cx + p, y: cy - p },
                D2D_POINT_2F { x: cx + p + l, y: cy - p },
                &brush,
                1.35,
                stroke,
            );
            // Bottom-left bracket pointing up-right toward center
            renderer.rt.DrawLine(
                D2D_POINT_2F { x: cx - p, y: cy + p + l },
                D2D_POINT_2F { x: cx - p, y: cy + p },
                &brush,
                1.35,
                stroke,
            );
            renderer.rt.DrawLine(
                D2D_POINT_2F { x: cx - p, y: cy + p },
                D2D_POINT_2F { x: cx - p - l, y: cy + p },
                &brush,
                1.35,
                stroke,
            );
        } else {
            // Outward corner brackets (enter fullscreen)
            let d = 4.6;
            let l = 3.2;
            // Top-right corner
            renderer.rt.DrawLine(
                D2D_POINT_2F { x: cx + d - l, y: cy - d },
                D2D_POINT_2F { x: cx + d, y: cy - d },
                &brush,
                1.35,
                stroke,
            );
            renderer.rt.DrawLine(
                D2D_POINT_2F { x: cx + d, y: cy - d },
                D2D_POINT_2F { x: cx + d, y: cy - d + l },
                &brush,
                1.35,
                stroke,
            );
            // Bottom-left corner
            renderer.rt.DrawLine(
                D2D_POINT_2F { x: cx - d, y: cy + d - l },
                D2D_POINT_2F { x: cx - d, y: cy + d },
                &brush,
                1.35,
                stroke,
            );
            renderer.rt.DrawLine(
                D2D_POINT_2F { x: cx - d, y: cy + d },
                D2D_POINT_2F { x: cx - d + l, y: cy + d },
                &brush,
                1.35,
                stroke,
            );
        }
    }
    Ok(())
}



pub fn draw_image_icon(renderer: &GlassRenderer, cx: f32, cy: f32, color: D2D1_COLOR_F) -> Result<()> {
    unsafe {
        let brush = renderer.solid_brush(color)?;
        let frame = windows::Win32::Graphics::Direct2D::D2D1_ROUNDED_RECT {
            rect: windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F {
                left: cx - 5.2,
                top: cy - 4.0,
                right: cx + 5.2,
                bottom: cy + 4.0,
            },
            radiusX: 1.6,
            radiusY: 1.6,
        };
        renderer.rt.DrawRoundedRectangle(&frame, &brush, 1.25, None);
        renderer.rt.FillEllipse(
            &D2D1_ELLIPSE {
                point: D2D_POINT_2F {
                    x: cx - 2.3,
                    y: cy - 1.4,
                },
                radiusX: 0.95,
                radiusY: 0.95,
            },
            &brush,
        );
        renderer.rt.DrawLine(
            D2D_POINT_2F {
                x: cx - 3.6,
                y: cy + 2.5,
            },
            D2D_POINT_2F {
                x: cx - 0.6,
                y: cy - 0.2,
            },
            &brush,
            1.2,
            Some(&renderer.round_stroke),
        );
        renderer.rt.DrawLine(
            D2D_POINT_2F {
                x: cx - 0.6,
                y: cy - 0.2,
            },
            D2D_POINT_2F {
                x: cx + 1.4,
                y: cy + 1.5,
            },
            &brush,
            1.2,
            Some(&renderer.round_stroke),
        );
        renderer.rt.DrawLine(
            D2D_POINT_2F {
                x: cx + 1.4,
                y: cy + 1.5,
            },
            D2D_POINT_2F {
                x: cx + 3.6,
                y: cy - 0.5,
            },
            &brush,
            1.2,
            Some(&renderer.round_stroke),
        );
    }
    Ok(())
}



pub fn draw_trash(renderer: &GlassRenderer, cx: f32, cy: f32, color: D2D1_COLOR_F) -> Result<()> {
    unsafe {
        let brush = renderer.solid_brush(color)?;
        // Handle
        renderer.rt.DrawLine(
            D2D_POINT_2F {
                x: cx - 1.6,
                y: cy - 4.6,
            },
            D2D_POINT_2F {
                x: cx + 1.6,
                y: cy - 4.6,
            },
            &brush,
            1.25,
            Some(&renderer.round_stroke),
        );
        // Lid
        renderer.rt.DrawLine(
            D2D_POINT_2F {
                x: cx - 4.4,
                y: cy - 2.9,
            },
            D2D_POINT_2F {
                x: cx + 4.4,
                y: cy - 2.9,
            },
            &brush,
            1.3,
            Some(&renderer.round_stroke),
        );
        // Bin body
        let body = windows::Win32::Graphics::Direct2D::D2D1_ROUNDED_RECT {
            rect: windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F {
                left: cx - 3.3,
                top: cy - 2.6,
                right: cx + 3.3,
                bottom: cy + 4.6,
            },
            radiusX: 1.2,
            radiusY: 1.2,
        };
        renderer.rt.DrawRoundedRectangle(&body, &brush, 1.25, None);
    }
    Ok(())
}



pub fn draw_check(
    renderer: &GlassRenderer,
    cx: f32,
    cy: f32,
    scale: f32,
    color: D2D1_COLOR_F,
) -> Result<()> {
    unsafe {
        let brush = renderer.solid_brush(color)?;
        renderer.rt.DrawLine(
            D2D_POINT_2F {
                x: cx - 3.4 * scale,
                y: cy + 0.2 * scale,
            },
            D2D_POINT_2F {
                x: cx - 0.8 * scale,
                y: cy + 2.8 * scale,
            },
            &brush,
            1.45,
            Some(&renderer.round_stroke),
        );
        renderer.rt.DrawLine(
            D2D_POINT_2F {
                x: cx - 0.8 * scale,
                y: cy + 2.8 * scale,
            },
            D2D_POINT_2F {
                x: cx + 3.6 * scale,
                y: cy - 2.6 * scale,
            },
            &brush,
            1.45,
            Some(&renderer.round_stroke),
        );
    }
    Ok(())
}



pub fn draw_clipboard_icon(
    renderer: &GlassRenderer,
    cx: f32,
    cy: f32,
    color: D2D1_COLOR_F,
) -> Result<()> {
    unsafe {
        let brush = renderer.solid_brush(color)?;
        let board = windows::Win32::Graphics::Direct2D::D2D1_ROUNDED_RECT {
            rect: windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F {
                left: cx - 6.0,
                top: cy - 6.5,
                right: cx + 6.0,
                bottom: cy + 8.0,
            },
            radiusX: 2.2,
            radiusY: 2.2,
        };
        renderer.rt.DrawRoundedRectangle(&board, &brush, 1.4, None);
        let clip = windows::Win32::Graphics::Direct2D::D2D1_ROUNDED_RECT {
            rect: windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F {
                left: cx - 3.0,
                top: cy - 8.2,
                right: cx + 3.0,
                bottom: cy - 5.0,
            },
            radiusX: 1.2,
            radiusY: 1.2,
        };
        renderer.rt.FillRoundedRectangle(&clip, &brush);
        for dy in [-1.4f32, 2.2] {
            renderer.rt.DrawLine(
                D2D_POINT_2F {
                    x: cx - 3.0,
                    y: cy + dy,
                },
                D2D_POINT_2F {
                    x: cx + 3.0,
                    y: cy + dy,
                },
                &brush,
                1.3,
                Some(&renderer.round_stroke),
            );
        }
    }
    Ok(())
}



/// Applies a local `(sx, sy)` scale followed by `(tx, ty)` translation on top of the current
/// render-target transform, always restoring the previous transform (even on error).
fn with_scale_translate<T>(
    renderer: &GlassRenderer,
    tx: f32,
    ty: f32,
    sx: f32,
    sy: f32,
    draw: impl FnOnce() -> Result<T>,
) -> Result<T> {
    let mut prev = windows::Foundation::Numerics::Matrix3x2::default();
    unsafe {
        renderer.rt.GetTransform(&mut prev);
        let next = windows::Foundation::Numerics::Matrix3x2 {
            M11: sx * prev.M11,
            M12: sx * prev.M12,
            M21: sy * prev.M21,
            M22: sy * prev.M22,
            M31: tx * prev.M11 + ty * prev.M21 + prev.M31,
            M32: tx * prev.M12 + ty * prev.M22 + prev.M32,
        };
        renderer.rt.SetTransform(&next);
    }
    let res = draw();
    renderer.restore_transform(prev);
    res
}

fn build_unit_blob_geometry(
    factory: &windows::Win32::Graphics::Direct2D::ID2D1Factory,
    pts: &[D2D_POINT_2F; 8],
) -> Result<windows::Win32::Graphics::Direct2D::ID2D1PathGeometry> {
    const N: usize = 8;
    let tangent = |idx: usize| -> (f32, f32) {
        let prev = pts[(idx + N - 1) % N];
        let next = pts[(idx + 1) % N];
        ((next.x - prev.x) / 6.0, (next.y - prev.y) / 6.0)
    };
    unsafe {
        let geom = factory.CreatePathGeometry()?;
        let sink = geom.Open()?;
        sink.BeginFigure(pts[0], D2D1_FIGURE_BEGIN_FILLED);
        for i in 0..N {
            let j = (i + 1) % N;
            let (tx1, ty1) = tangent(i);
            let (tx2, ty2) = tangent(j);
            sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                point1: D2D_POINT_2F {
                    x: pts[i].x + tx1,
                    y: pts[i].y + ty1,
                },
                point2: D2D_POINT_2F {
                    x: pts[j].x - tx2,
                    y: pts[j].y - ty2,
                },
                point3: pts[j],
            });
        }
        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        sink.Close()?;
        Ok(geom)
    }
}

#[derive(Default)]
struct BlobGeomCache {
    agent_bodies: std::collections::HashMap<(bool, i8, u16), windows::Win32::Graphics::Direct2D::ID2D1PathGeometry>,
    sleeping_bodies: std::collections::HashMap<u8, windows::Win32::Graphics::Direct2D::ID2D1PathGeometry>,
    codex_band: Option<windows::Win32::Graphics::Direct2D::ID2D1PathGeometry>,
    cursor_ears: Option<windows::Win32::Graphics::Direct2D::ID2D1PathGeometry>,
    gemini_sparkle: Option<windows::Win32::Graphics::Direct2D::ID2D1PathGeometry>,
}

thread_local! {
    static BLOB_GEOM_CACHE: std::cell::RefCell<BlobGeomCache> =
        std::cell::RefCell::new(BlobGeomCache::default());
}

fn cached_agent_body_geom(
    factory: &windows::Win32::Graphics::Direct2D::ID2D1Factory,
    is_claude: bool,
    tilt: f32,
    phase: f32,
) -> Result<windows::Win32::Graphics::Direct2D::ID2D1PathGeometry> {
    use std::f32::consts::TAU;
    let tilt_q = (tilt * 40.0).round().clamp(-120.0, 120.0) as i8;
    let phase_wrapped = phase.rem_euclid(TAU * 2.0);
    let phase_q = (phase_wrapped * 12.0).round() as u16;
    let key = (is_claude, tilt_q, phase_q);
    BLOB_GEOM_CACHE.with(|cell| {
        let mut cache = cell.borrow_mut();
        if let Some(geom) = cache.agent_bodies.get(&key) {
            return Ok(geom.clone());
        }
        if cache.agent_bodies.len() > 160 {
            cache.agent_bodies.clear();
        }
        let tilt_v = tilt_q as f32 / 40.0;
        let phase_v = phase_q as f32 / 12.0;
        const N: usize = 8;
        let mut pts = [D2D_POINT_2F { x: 0.0, y: 0.0 }; N];
        for i in 0..N {
            let a = (i as f32 / N as f32) * TAU + tilt_v * 0.35;
            let ripple = 1.0
                + 0.085 * (a * 2.0 + phase_v * 1.5).sin()
                + 0.055 * (a * 3.0 - phase_v * 1.1).cos();
            let claude_nub = if is_claude && a.sin() > 0.35 {
                0.14 * (a * 4.0 + phase_v * 2.2).sin().abs()
            } else {
                0.0
            };
            let drop_widen = 1.0 + a.sin().max(0.0) * 0.10 - (-a.sin()).max(0.0) * 0.04;
            let rr = ripple + claude_nub;
            pts[i] = D2D_POINT_2F {
                x: a.cos() * rr * drop_widen,
                y: a.sin() * rr,
            };
        }
        let geom = build_unit_blob_geometry(factory, &pts)?;
        cache.agent_bodies.insert(key, geom.clone());
        Ok(geom)
    })
}

fn cached_sleeping_body_geom(
    factory: &windows::Win32::Graphics::Direct2D::ID2D1Factory,
    phase: f32,
) -> Result<windows::Win32::Graphics::Direct2D::ID2D1PathGeometry> {
    use std::f32::consts::TAU;
    const STEPS: u8 = 32;
    let t = (phase * 0.7).rem_euclid(TAU) / TAU;
    let step = ((t * STEPS as f32).round() as u8) % STEPS;
    BLOB_GEOM_CACHE.with(|cell| {
        let mut cache = cell.borrow_mut();
        if let Some(geom) = cache.sleeping_bodies.get(&step) {
            return Ok(geom.clone());
        }
        let phase_arg = (step as f32 / STEPS as f32) * TAU;
        const N: usize = 8;
        let mut pts = [D2D_POINT_2F { x: 0.0, y: 0.0 }; N];
        for i in 0..N {
            let a = (i as f32 / N as f32) * TAU;
            let ripple = 1.0 + 0.045 * (a * 2.0 + phase_arg).sin();
            let drop_widen = 1.0 + a.sin().max(0.0) * 0.14 - (-a.sin()).max(0.0) * 0.06;
            pts[i] = D2D_POINT_2F {
                x: a.cos() * ripple * drop_widen,
                y: a.sin() * ripple,
            };
        }
        let geom = build_unit_blob_geometry(factory, &pts)?;
        cache.sleeping_bodies.insert(step, geom.clone());
        Ok(geom)
    })
}

fn cached_codex_band_geom(
    factory: &windows::Win32::Graphics::Direct2D::ID2D1Factory,
) -> Result<windows::Win32::Graphics::Direct2D::ID2D1PathGeometry> {
    BLOB_GEOM_CACHE.with(|cell| {
        let mut cache = cell.borrow_mut();
        if let Some(geom) = cache.codex_band.as_ref() {
            return Ok(geom.clone());
        }
        unsafe {
            let band = factory.CreatePathGeometry()?;
            let bs = band.Open()?;
            bs.BeginFigure(
                D2D_POINT_2F { x: -0.98, y: -0.04 },
                windows::Win32::Graphics::Direct2D::Common::D2D1_FIGURE_BEGIN_HOLLOW,
            );
            bs.AddBezier(&D2D1_BEZIER_SEGMENT {
                point1: D2D_POINT_2F { x: -0.98, y: -1.40 },
                point2: D2D_POINT_2F { x: 0.98, y: -1.40 },
                point3: D2D_POINT_2F { x: 0.98, y: -0.04 },
            });
            bs.EndFigure(windows::Win32::Graphics::Direct2D::Common::D2D1_FIGURE_END_OPEN);
            bs.Close()?;
            cache.codex_band = Some(band.clone());
            Ok(band)
        }
    })
}

fn cached_cursor_ears_geom(
    factory: &windows::Win32::Graphics::Direct2D::ID2D1Factory,
) -> Result<windows::Win32::Graphics::Direct2D::ID2D1PathGeometry> {
    BLOB_GEOM_CACHE.with(|cell| {
        let mut cache = cell.borrow_mut();
        if let Some(geom) = cache.cursor_ears.as_ref() {
            return Ok(geom.clone());
        }
        unsafe {
            let ear_geom = factory.CreatePathGeometry()?;
            let es = ear_geom.Open()?;
            for side in [-1.0f32, 1.0] {
                es.BeginFigure(
                    D2D_POINT_2F { x: side * 0.28, y: -0.72 },
                    D2D1_FIGURE_BEGIN_FILLED,
                );
                es.AddLine(D2D_POINT_2F { x: side * 0.72, y: -1.18 });
                es.AddLine(D2D_POINT_2F { x: side * 0.68, y: -0.56 });
                es.EndFigure(D2D1_FIGURE_END_CLOSED);
            }
            es.Close()?;
            cache.cursor_ears = Some(ear_geom.clone());
            Ok(ear_geom)
        }
    })
}

fn cached_gemini_sparkle_geom(
    factory: &windows::Win32::Graphics::Direct2D::ID2D1Factory,
) -> Result<windows::Win32::Graphics::Direct2D::ID2D1PathGeometry> {
    BLOB_GEOM_CACHE.with(|cell| {
        let mut cache = cell.borrow_mut();
        if let Some(geom) = cache.gemini_sparkle.as_ref() {
            return Ok(geom.clone());
        }
        unsafe {
            let sp = factory.CreatePathGeometry()?;
            let s = sp.Open()?;
            let ir = 0.30;
            s.BeginFigure(D2D_POINT_2F { x: 0.0, y: -1.0 }, D2D1_FIGURE_BEGIN_FILLED);
            s.AddLine(D2D_POINT_2F { x: ir, y: -ir });
            s.AddLine(D2D_POINT_2F { x: 1.0, y: 0.0 });
            s.AddLine(D2D_POINT_2F { x: ir, y: ir });
            s.AddLine(D2D_POINT_2F { x: 0.0, y: 1.0 });
            s.AddLine(D2D_POINT_2F { x: -ir, y: ir });
            s.AddLine(D2D_POINT_2F { x: -1.0, y: 0.0 });
            s.AddLine(D2D_POINT_2F { x: -ir, y: -ir });
            s.EndFigure(D2D1_FIGURE_END_CLOSED);
            s.Close()?;
            cache.gemini_sparkle = Some(sp.clone());
            Ok(sp)
        }
    })
}

/// Draws the animated "Living Fluid Kaze-Blob" agent mascot in Direct2D.
/// Uses an organic 8-point rippling cubic Bézier loop, state-driven bounce/squash,
/// a subtle liquid-glass highlight crescent, parallax expressive eyes, and a minimal
/// per-agent accessory so every agent feels distinct yet cohesive.
pub fn draw_agent_blob(
    renderer: &GlassRenderer,
    cx: f32,
    cy: f32,
    radius: f32,
    source: crate::state::LiveSource,
    item_state: crate::state::LiveItemState,
    phase: f32,
    fallback_accent: D2D1_COLOR_F,
) -> Result<()> {
    use crate::state::{LiveItemState, LiveSource};
    use std::f32::consts::TAU;
    use windows::Win32::Graphics::Direct2D::D2D1_ROUNDED_RECT;
    use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;

    let base_color = source.mascot_color(fallback_accent);

    // State-driven bounce & squash-stretch
    let (bob_y, sx, sy, look_x, look_y, tilt) = match item_state {
        LiveItemState::Working => {
            // Energetic little grind/bounce when working hard!
            let b = (phase * 2.4).sin();
            (
                -b.abs() * radius * 0.20,
                1.0 + b * 0.075,
                1.0 - b * 0.075,
                (phase * 1.1).sin() * radius * 0.08,
                (phase * 0.7).cos() * radius * 0.03,
                (phase * 1.3).sin() * 0.11,
            )
        }
        LiveItemState::Waiting => {
            let b = (phase * 2.2).sin();
            (
                -b.abs() * radius * 0.16,
                1.0 - b * 0.05,
                1.0 + b * 0.05,
                0.0,
                -radius * 0.06,
                (phase * 1.4).sin() * 0.12,
            )
        }
        LiveItemState::Done => {
            let b = (phase * 1.8).sin().max(0.0);
            (
                -b * radius * 0.12,
                1.0 + b * 0.04,
                1.0 - b * 0.04,
                0.0,
                -radius * 0.02,
                0.0,
            )
        }
        LiveItemState::Error => {
            let shake = (phase * 8.0).sin() * radius * 0.04;
            (0.0, 1.04, 0.96, shake, 0.0, 0.0)
        }
        LiveItemState::Info => (
            -(phase * 1.1).sin() * radius * 0.06,
            1.0,
            1.0,
            0.0,
            0.0,
            0.0,
        ),
    };

    let bx = cx;
    let by = cy + bob_y;
    let rx = radius * sx;
    let ry = radius * sy;

    // Back-layer accessory: Antigravity orbital halo behind upper edge
    if source == LiveSource::Antigravity {
        unsafe {
            let halo_color = D2D1_COLOR_F {
                r: (base_color.r + 0.35).min(1.0),
                g: (base_color.g + 0.35).min(1.0),
                b: 1.0,
                a: base_color.a * 0.85,
            };
            let brush = renderer.solid_brush(halo_color)?;
            let halo = D2D1_ELLIPSE {
                point: D2D_POINT_2F {
                    x: bx,
                    y: by - ry * 0.88,
                },
                radiusX: rx * 0.82,
                radiusY: ry * 0.24,
            };
            renderer.rt.DrawEllipse(&halo, &brush, (radius * 0.11).max(1.1), None);
        }
    }

    let geom = cached_agent_body_geom(&renderer.d2d_factory, source == LiveSource::Claude, tilt, phase)?;

    unsafe {
        let body_brush = renderer.solid_brush(base_color)?;
        with_scale_translate(renderer, bx, by, rx, ry, || {
            renderer.rt.FillGeometry(&geom, &body_brush, None);
            Ok(())
        })?;

        // Soft top-left liquid-glass glossy crescent highlight
        let highlight = D2D1_COLOR_F {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: base_color.a * 0.34,
        };
        let hl_brush = renderer.solid_brush(highlight)?;
        let hl = D2D1_ELLIPSE {
            point: D2D_POINT_2F {
                x: bx - rx * 0.30,
                y: by - ry * 0.36,
            },
            radiusX: rx * 0.34,
            radiusY: ry * 0.17,
        };
        renderer.rt.FillEllipse(&hl, &hl_brush);

        // Per-agent top/side accessories
        match source {
            LiveSource::Claude => {
                // Iconic Claude warm 4-point starburst pin perched cleanly on the upper-right crown
                let sway = (phase * 1.4).sin() * radius * 0.03 + tilt * radius * 0.25;
                let pulse = 1.0 + (phase * 2.1).sin() * 0.06;
                let sx = bx + rx * 0.62 + sway;
                let sy = by - ry * 0.66;
                let outer_r = (radius * 0.42 * pulse).max(2.8);
                let inner_r = outer_r * 0.28;

                // Soft warm glow behind the starburst so it reads cleanly on dark & glass surfaces
                let g_in = D2D1_COLOR_F {
                    r: 1.0,
                    g: 0.72,
                    b: 0.44,
                    a: base_color.a * 0.42,
                };
                let g_out = D2D1_COLOR_F { a: 0.0, ..g_in };
                let _ = renderer.draw_radial_glow(sx, sy, outer_r * 1.9, outer_r * 1.9, g_in, g_out);

                let star = renderer.d2d_factory.CreatePathGeometry()?;
                let ss = star.Open()?;
                let rot = (phase * 0.8).sin() * 0.10 - 0.18;
                let pt = |ang: f32, r: f32| D2D_POINT_2F {
                    x: sx + (ang + rot).cos() * r,
                    y: sy + (ang + rot).sin() * r,
                };
                let step = std::f32::consts::FRAC_PI_4;
                ss.BeginFigure(pt(0.0, outer_r), D2D1_FIGURE_BEGIN_FILLED);
                for i in 1..8 {
                    let r = if i % 2 == 0 { outer_r } else { inner_r };
                    ss.AddLine(pt(i as f32 * step, r));
                }
                ss.EndFigure(D2D1_FIGURE_END_CLOSED);
                ss.Close()?;

                let star_brush = renderer.solid_brush(D2D1_COLOR_F {
                    r: 1.0,
                    g: 0.90,
                    b: 0.74,
                    a: base_color.a * 0.98,
                })?;
                renderer.rt.FillGeometry(&star, &star_brush, None);

                // Tiny companion sparkle dot near top-left of the pin
                let dot_r = (radius * 0.09).max(0.85);
                renderer.rt.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: D2D_POINT_2F {
                            x: sx - outer_r * 0.95,
                            y: sy - outer_r * 0.62,
                        },
                        radiusX: dot_r,
                        radiusY: dot_r,
                    },
                    &star_brush,
                );
            }
            LiveSource::Codex => {
                // High-contrast emerald-mint headphones (stays crisp on OLED black, dark glass, and cool-grey body)
                let band_brush = renderer.solid_brush(D2D1_COLOR_F {
                    r: 0.36,
                    g: 0.88,
                    b: 0.66,
                    a: base_color.a * 0.98,
                })?;
                let rim_brush = renderer.solid_brush(D2D1_COLOR_F {
                    r: 0.76,
                    g: 0.99,
                    b: 0.89,
                    a: base_color.a * 0.95,
                })?;
                let cup_brush = renderer.solid_brush(D2D1_COLOR_F {
                    r: 0.24,
                    g: 0.78,
                    b: 0.56,
                    a: base_color.a * 0.98,
                })?;
                let band = cached_codex_band_geom(&renderer.d2d_factory)?;
                let band_w = rx * 0.98;
                let cup_y = by - ry * 0.04;
                let stroke_unit = ((radius * 0.15).max(1.4) / radius.max(1.0)).max(0.05);
                with_scale_translate(renderer, bx, by, rx, ry, || {
                    renderer.rt.DrawGeometry(
                        &band,
                        &band_brush,
                        stroke_unit,
                        Some(&renderer.round_stroke),
                    );
                    Ok(())
                })?;
                let cup_rx = (radius * 0.19).max(1.4);
                let cup_ry = (radius * 0.30).max(2.1);
                for side in [-1.0f32, 1.0] {
                    let cx = bx + side * band_w;
                    let cup = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: cx - cup_rx,
                            top: cup_y - cup_ry,
                            right: cx + cup_rx,
                            bottom: cup_y + cup_ry,
                        },
                        radiusX: cup_rx,
                        radiusY: cup_rx,
                    };
                    renderer.rt.FillRoundedRectangle(&cup, &cup_brush);
                    renderer.rt.DrawRoundedRectangle(
                        &cup,
                        &rim_brush,
                        (radius * 0.095).max(1.0),
                        None,
                    );
                }
            }
            LiveSource::Cursor => {
                // Crisp tiny pointed ear-tufts (cached unit geometry)
                let ear_geom = cached_cursor_ears_geom(&renderer.d2d_factory)?;
                with_scale_translate(renderer, bx, by, rx, ry, || {
                    renderer.rt.FillGeometry(&ear_geom, &body_brush, None);
                    Ok(())
                })?;
            }
            LiveSource::Windsurf => {
                // Sweeping little wave-curl crest on top
                let crest = renderer.solid_brush(D2D1_COLOR_F {
                    r: (base_color.r + 0.28).min(1.0),
                    g: 1.0,
                    b: (base_color.b + 0.22).min(1.0),
                    a: base_color.a * 0.9,
                })?;
                renderer.rt.DrawLine(
                    D2D_POINT_2F {
                        x: bx - rx * 0.18,
                        y: by - ry * 0.85,
                    },
                    D2D_POINT_2F {
                        x: bx + rx * 0.42,
                        y: by - ry * 1.14,
                    },
                    &crest,
                    (radius * 0.18).max(1.5),
                    Some(&renderer.round_stroke),
                );
            }
            LiveSource::Gemini => {
                // Floating 4-point sparkle beside upper-right edge (cached unit geometry)
                let spx = bx + rx * 0.92;
                let spy = by - ry * 0.78 + (phase * 2.5).sin() * radius * 0.08;
                let sr = radius * (0.28 + 0.05 * (phase * 3.0).sin());
                let sparkle_brush = renderer.solid_brush(D2D1_COLOR_F {
                    r: 0.94,
                    g: 0.96,
                    b: 1.0,
                    a: base_color.a * 0.95,
                })?;
                let sp = cached_gemini_sparkle_geom(&renderer.d2d_factory)?;
                with_scale_translate(renderer, spx, spy, sr, sr, || {
                    renderer.rt.FillGeometry(&sp, &sparkle_brush, None);
                    Ok(())
                })?;
            }
            LiveSource::Terminal => {
                // Tiny glowing mini antenna
                let stem_brush = renderer.solid_brush(D2D1_COLOR_F {
                    r: base_color.r,
                    g: base_color.g,
                    b: base_color.b,
                    a: base_color.a * 0.92,
                })?;
                let tip_y = by - ry * 1.24;
                renderer.rt.DrawLine(
                    D2D_POINT_2F { x: bx, y: by - ry * 0.85 },
                    D2D_POINT_2F { x: bx, y: tip_y },
                    &stem_brush,
                    (radius * 0.11).max(1.1),
                    Some(&renderer.round_stroke),
                );
                renderer.rt.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: D2D_POINT_2F { x: bx, y: tip_y },
                        radiusX: (radius * 0.14).max(1.2),
                        radiusY: (radius * 0.14).max(1.2),
                    },
                    &renderer.solid_brush(D2D1_COLOR_F {
                        r: 0.92,
                        g: 1.0,
                        b: 0.95,
                        a: base_color.a,
                    })?,
                );
            }
            _ => {}
        }

        // Expressive parallax eyes
        let eye_dx = radius * 0.30;
        let eye_y = by - radius * 0.02 + look_y;
        let eye_color = D2D1_COLOR_F {
            r: 0.05,
            g: 0.06,
            b: 0.09,
            a: base_color.a * 0.92,
        };
        let eye_brush = renderer.solid_brush(eye_color)?;
        let eye_stroke = (radius * 0.14).max(1.25);

        // Natural blink during working/info
        let blinking = matches!(item_state, LiveItemState::Working | LiveItemState::Info)
            && (phase % (TAU * 2.0)) > (TAU * 2.0 - 0.24);

        for side in [-1.0f32, 1.0] {
            let ex = bx + side * eye_dx + look_x;
            match item_state {
                LiveItemState::Done => {
                    // Happy ^ ^ eyes
                    let ew = radius * 0.14;
                    let eh = radius * 0.10;
                    renderer.rt.DrawLine(
                        D2D_POINT_2F { x: ex - ew, y: eye_y + eh * 0.4 },
                        D2D_POINT_2F { x: ex, y: eye_y - eh * 0.8 },
                        &eye_brush,
                        eye_stroke,
                        Some(&renderer.round_stroke),
                    );
                    renderer.rt.DrawLine(
                        D2D_POINT_2F { x: ex, y: eye_y - eh * 0.8 },
                        D2D_POINT_2F { x: ex + ew, y: eye_y + eh * 0.4 },
                        &eye_brush,
                        eye_stroke,
                        Some(&renderer.round_stroke),
                    );
                }
                LiveItemState::Working => {
                    // Cute determined > < eyes when working hard!
                    let ew = radius * 0.135;
                    let eh = radius * 0.11;
                    let tip = -side * ew;
                    renderer.rt.DrawLine(
                        D2D_POINT_2F { x: ex - tip, y: eye_y - eh },
                        D2D_POINT_2F { x: ex + tip, y: eye_y },
                        &eye_brush,
                        eye_stroke,
                        Some(&renderer.round_stroke),
                    );
                    renderer.rt.DrawLine(
                        D2D_POINT_2F { x: ex + tip, y: eye_y },
                        D2D_POINT_2F { x: ex - tip, y: eye_y + eh },
                        &eye_brush,
                        eye_stroke,
                        Some(&renderer.round_stroke),
                    );
                }
                LiveItemState::Error => {
                    // X X eyes on error (clearly distinct from Working's > <)
                    let ew = radius * 0.11;
                    renderer.rt.DrawLine(
                        D2D_POINT_2F { x: ex - ew, y: eye_y - ew },
                        D2D_POINT_2F { x: ex + ew, y: eye_y + ew },
                        &eye_brush,
                        eye_stroke,
                        Some(&renderer.round_stroke),
                    );
                    renderer.rt.DrawLine(
                        D2D_POINT_2F { x: ex - ew, y: eye_y + ew },
                        D2D_POINT_2F { x: ex + ew, y: eye_y - ew },
                        &eye_brush,
                        eye_stroke,
                        Some(&renderer.round_stroke),
                    );
                }
                LiveItemState::Waiting => {
                    // Curious wide o o eyes
                    renderer.rt.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: D2D_POINT_2F { x: ex, y: eye_y },
                            radiusX: (radius * 0.14).max(1.2),
                            radiusY: (radius * 0.18).max(1.5),
                        },
                        &eye_brush,
                    );
                }
                LiveItemState::Info => {
                    if blinking {
                        renderer.rt.DrawLine(
                            D2D_POINT_2F { x: ex - radius * 0.12, y: eye_y },
                            D2D_POINT_2F { x: ex + radius * 0.12, y: eye_y },
                            &eye_brush,
                            eye_stroke,
                            Some(&renderer.round_stroke),
                        );
                    } else {
                        renderer.rt.FillEllipse(
                            &D2D1_ELLIPSE {
                                point: D2D_POINT_2F { x: ex, y: eye_y },
                                radiusX: (radius * 0.11).max(1.0),
                                radiusY: (radius * 0.17).max(1.4),
                            },
                            &eye_brush,
                        );
                    }
                }
            }
        }

        // Front-layer eye accessory: Copilot visor
        if source == LiveSource::Copilot {
            let visor = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: bx - rx * 0.70,
                    top: eye_y - radius * 0.24,
                    right: bx + rx * 0.70,
                    bottom: eye_y + radius * 0.24,
                },
                radiusX: radius * 0.20,
                radiusY: radius * 0.20,
            };
            let v_brush = renderer.solid_brush(D2D1_COLOR_F {
                r: 0.06,
                g: 0.14,
                b: 0.22,
                a: base_color.a * 0.34,
            })?;
            let v_rim = renderer.solid_brush(D2D1_COLOR_F {
                r: 0.88,
                g: 0.97,
                b: 1.0,
                a: base_color.a * 0.78,
            })?;
            renderer.rt.FillRoundedRectangle(&visor, &v_brush);
            renderer.rt.DrawRoundedRectangle(&visor, &v_rim, (radius * 0.085).max(0.9), None);
        }

        // Tiny corner status dot for Waiting / Done / Error
        let badge = match item_state {
            LiveItemState::Waiting => Some(D2D1_COLOR_F { r: 1.0, g: 0.72, b: 0.22, a: base_color.a }),
            LiveItemState::Done => Some(D2D1_COLOR_F { r: 0.26, g: 0.86, b: 0.54, a: base_color.a }),
            LiveItemState::Error => Some(D2D1_COLOR_F { r: 0.96, g: 0.36, b: 0.36, a: base_color.a }),
            _ => None,
        };
        if let Some(bc) = badge {
            let br = (radius * 0.28).max(2.4);
            let bd_x = bx + rx * 0.78;
            let bd_y = by + ry * 0.72;
            renderer.rt.FillEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F { x: bd_x, y: bd_y },
                    radiusX: br,
                    radiusY: br,
                },
                &renderer.solid_brush(bc)?,
            );
            renderer.rt.DrawEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F { x: bd_x, y: bd_y },
                    radiusX: br,
                    radiusY: br,
                },
                &renderer.solid_brush(D2D1_COLOR_F {
                    r: 0.04,
                    g: 0.05,
                    b: 0.08,
                    a: base_color.a * 0.85,
                })?,
                1.0,
                None,
            );
        }
    }

    Ok(())
}

/// Draws Kaze's original Fluid Blob gently sleeping with closed curved eyes and
/// rising fading `z` / `Z` characters — used on the Today -> Live card when idle.
pub fn draw_sleeping_blob(
    renderer: &GlassRenderer,
    cx: f32,
    cy: f32,
    radius: f32,
    phase: f32,
    accent: D2D1_COLOR_F,
) -> Result<()> {
    let breath = (phase * 0.85).sin();
    let rx = radius * (1.0 + breath * 0.055);
    let ry = radius * (0.94 - breath * 0.045);
    let bx = cx;
    let by = cy + breath * radius * 0.04;

    let geom = cached_sleeping_body_geom(&renderer.d2d_factory, phase)?;

    unsafe {
        // Soft calm translucent sleep tint
        let body = D2D1_COLOR_F {
            r: accent.r,
            g: accent.g,
            b: accent.b,
            a: accent.a * 0.78,
        };
        let body_brush = renderer.solid_brush(body)?;
        with_scale_translate(renderer, bx, by, rx, ry, || {
            renderer.rt.FillGeometry(&geom, &body_brush, None);
            Ok(())
        })?;

        // Soft glossy highlight
        let hl = D2D1_ELLIPSE {
            point: D2D_POINT_2F { x: bx - rx * 0.28, y: by - ry * 0.34 },
            radiusX: rx * 0.32,
            radiusY: ry * 0.15,
        };
        renderer.rt.FillEllipse(
            &hl,
            &renderer.solid_brush(D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: accent.a * 0.26 })?,
        );

        // Closed sleepy curved eyes (gentle downward arcs drawn with 2 segments)
        let eye_brush = renderer.solid_brush(D2D1_COLOR_F { r: 0.05, g: 0.06, b: 0.09, a: accent.a * 0.88 })?;
        let stroke = (radius * 0.12).max(1.1);
        let eye_dx = radius * 0.30;
        let eye_y = by + radius * 0.06;
        let ew = radius * 0.14;
        for side in [-1.0f32, 1.0] {
            let ex = bx + side * eye_dx;
            renderer.rt.DrawLine(
                D2D_POINT_2F { x: ex - ew, y: eye_y - ew * 0.28 },
                D2D_POINT_2F { x: ex, y: eye_y + ew * 0.28 },
                &eye_brush,
                stroke,
                Some(&renderer.round_stroke),
            );
            renderer.rt.DrawLine(
                D2D_POINT_2F { x: ex, y: eye_y + ew * 0.28 },
                D2D_POINT_2F { x: ex + ew, y: eye_y - ew * 0.28 },
                &eye_brush,
                stroke,
                Some(&renderer.round_stroke),
            );
        }

        // Floating animated `z` / `Z` glyphs rising gently from upper-right
        for i in 0..3 {
            let t = ((phase * 0.28 + i as f32 * 0.33) % 1.0).clamp(0.0, 1.0);
            let fade = (t * std::f32::consts::PI).sin().max(0.0) * 0.85;
            let z_size = radius * (0.20 + 0.14 * t);
            let zx = bx + rx * 0.68 + t * radius * 0.68 + (t * 5.0).sin() * radius * 0.08;
            let zy = by - ry * 0.48 - t * radius * 1.15;
            let zb = renderer.solid_brush(D2D1_COLOR_F {
                r: 0.92,
                g: 0.94,
                b: 1.0,
                a: accent.a * fade,
            })?;
            let zs = (z_size * 0.28).max(0.95);
            // Crisp vector Z (top bar, diagonal, bottom bar)
            let p_tl = D2D_POINT_2F { x: zx - z_size * 0.5, y: zy - z_size * 0.5 };
            let p_tr = D2D_POINT_2F { x: zx + z_size * 0.5, y: zy - z_size * 0.5 };
            let p_bl = D2D_POINT_2F { x: zx - z_size * 0.5, y: zy + z_size * 0.5 };
            let p_br = D2D_POINT_2F { x: zx + z_size * 0.5, y: zy + z_size * 0.5 };
            renderer.rt.DrawLine(p_tl, p_tr, &zb, zs, Some(&renderer.round_stroke));
            renderer.rt.DrawLine(p_tr, p_bl, &zb, zs, Some(&renderer.round_stroke));
            renderer.rt.DrawLine(p_bl, p_br, &zb, zs, Some(&renderer.round_stroke));
        }
    }
    Ok(())
}
