use std::io::Cursor;

use crate::{DocOut, render::{RenderError, Semantic, ir::{self, Block, Link, Run, RunText}, semantic::PageCtx}, style::{Align, FontFamily, Role, Style}};
use crate::resources::{FileId, Id};
use crate::Feature;
use docx_rs as d;
pub(crate) struct Docx;


impl Semantic for Docx {
    fn out(&self) -> crate::DocOut {
        DocOut::Docx
    }

    fn supports(&self, feature: Feature) -> bool {
        match feature {
            Feature::Color | Feature::ColumnWidths | Feature::Formula | Feature::ImageScale | Feature::MergedCells | Feature::Notes | Feature::Paging | Feature::Strike | Feature::Underline | Feature::Color => true,
            Feature::PagingTableHeaders => false
        }
    }

    fn ext(&self) -> &'static str {
        "docx"
    }

    fn assets(&self, _style: &crate::style::Style) -> Vec<crate::OutFile> {
        Vec::new()
    }
    
    fn page(&self, doc: &crate::render::ir::Doc, ctx: &super::PageCtx) -> Result<Vec<u8>, RenderError> {
        let mut out = create_style(d::Docx::new(), &ctx.style);
        out = write_doc(out, doc, ctx, false);
        let mut cursor = Cursor::new(Vec::new());
        out.build().pack(&mut cursor)?;
        Ok(cursor.into_inner())
    }
    
    fn joined(&self, project: &crate::render::ir::Project, ctx: &super::PageCtx) -> Result<Vec<u8>, RenderError> {
        let mut out = create_style(d::Docx::new(), &ctx.style);
        for (i, doc) in project.docs.iter().enumerate() {
            out = write_doc(out, doc, ctx, true);
        }
        let mut cursor = Cursor::new(Vec::new());
        out.build().pack(&mut cursor)?;
        Ok(cursor.into_inner())
    }

}

fn font_name(family: &FontFamily) -> String {
    family.fallback.split(',').next().unwrap_or(family.name).trim().trim_matches(['"', '\'']).to_string()
}

fn run_fonts(name: &str) -> d::RunFonts {
    d::RunFonts::new().ascii(name).hi_ansi(name).east_asia(name).cs(name)
}

fn create_style(mut out: d::Docx, style: &Style) -> d::Docx {
    fn tw(pt: f32) -> i32 {
        (pt * 20.0).round() as i32
    }

    fn half_pt(pt: f32) -> usize {
        (pt * 2.0).round().max(1.0) as usize
    }

    fn role_style(id: &str, name: &str, role: &Role, style: &Style) -> d::Style {
        let first = role.first - role.rest;
        let special = if first > 0.0 {
            Some(d::SpecialIndentType::FirstLine(tw(first)))
        } else if first < 0.0 {
            Some(d::SpecialIndentType::Hanging(tw(-first)))
        } else {
            None
        };
        let spacing = d::LineSpacing::new()
            .line_rule(d::LineSpacingType::AtLeast)
            .line(tw(role.lh))
            .before(tw(role.space_before + role.marg_before).max(0) as u32)
            .after(tw(role.space_after + role.marg_after).max(0) as u32);
        let align = match role.align {
            Align::Justify => d::AlignmentType::Both,
            Align::Left => d::AlignmentType::Left,
            Align::Center => d::AlignmentType::Center,
            Align::Right => d::AlignmentType::Right,
        };

        let mut s = d::Style::new(id, d::StyleType::Paragraph)
            .name(name)
            .q_format(true)
            .fonts(run_fonts(&font_name(style.fonts.family(role.font))))
            .size(half_pt(role.size))
            .align(align)
            .line_spacing(spacing)
            .indent(Some(tw(role.rest)), special, None, None);
        if role.font.bold {
            s = s.bold();
        }
        if role.font.italic {
            s = s.italic();
        }
        if let Some(color) = role.text_color {
            s = s.color(color.to_hex_tag().trim_start_matches('#'));
        }
        if role.upper {
            s.run_property = s.run_property.caps();
        }
        s.paragraph_property = s.paragraph_property
            .keep_next(role.keep_with_next)
            .page_break_before(role.break_before)
            .widow_control(role.min_first >= 2 || role.min_last >= 2);
        s
    }

    out = out
        .default_fonts(run_fonts(&font_name(&style.fonts.body)))
        .default_size(half_pt(style.body.size));

    if let Some(page) = &style.page {
        out = out
            .page_size(tw(page.width) as u32, tw(page.height) as u32)
            .page_margin(
                d::PageMargin::new()
                    .top(tw(page.top))
                    .right(tw(page.right))
                    .bottom(tw(page.bottom))
                    .left(tw(page.left)),
            );
    }

    let mut styles = vec![
        role_style("Body", "Body", &style.body, style),
        role_style("Comment", "Comment", &style.comment, style),
        role_style("Title", "Title", &style.doc_title, style).next("Body"),
        role_style("List", "List", &style.list, style),
        role_style("Figure", "Figure", &style.figure, style),
        role_style("Formula", "Formula", &style.formula, style),
        role_style("FormulaCaption", "Formula Caption", &style.formula_cap.role, style),
        role_style("Code", "Code", &style.code, style),
        role_style("Table", "Table", &style.table, style),
        role_style("TableCell", "Table Cell", &style.cell, style),
        role_style("TableHead", "Table Head", &style.head_cell, style),
        role_style("FootnoteText", "footnote text", &style.notes.role, style),
    ];

    let caps = style.captions();
    for (id, name, cap) in [
        ("TableCaption", "Table Caption", &caps.table),
        ("ImageCaption", "Image Caption", &caps.image),
        ("CodeCaption", "Code Caption", &caps.code),
    ] {
        let mut s = role_style(id, name, &cap.role, style);
        if !cap.caption_after {
            s.paragraph_property = s.paragraph_property.keep_next(true);
        }
        styles.push(s);
    }

    for (i, role) in style.headers.iter().enumerate() {
        styles.push(
            role_style(&format!("Heading{}", i + 1), &format!("heading {}", i + 1), role, style)
                .outline_lvl(i)
                .next("Body"),
        );
    }

    if let Some(toc) = &style.toc {
        styles.push(role_style("TOCHeading", "TOC Heading", &toc.title_role, style).next("Body"));
        for level in 1..=toc.max_level {
            let shift = style.list_step * (level - 1) as f32;
            let entry = Role { first: toc.entry.first + shift, rest: toc.entry.rest + shift, ..toc.entry };
            styles.push(role_style(&format!("TOC{level}"), &format!("toc {level}"), &entry, style));
        }
    }

    for s in styles {
        out = out.add_style(s);
    }
    out
}

fn write_doc(mut out: d::Docx, doc: &ir::Doc, ctx: &PageCtx, joined: bool) -> d::Docx {
    let w = Writer {ctx, file: doc.file, joined};
    for block in &doc.blocks {
        out = w.block(out, block)
    }
    out
}


struct Writer<'a> {
    ctx: &'a PageCtx<'a>,
    file: Id<FileId>,
    joined: bool,
}

impl Writer<'_> {
    fn run(&self, run: &Run) -> d::Run {
        let style = self.ctx.style;
        let mut r = match &run.text {
            RunText::Text(s) => d::Run::new().add_text(s),
            RunText::Space => d::Run::new().add_text(" "),
            RunText::Ref(i) => d::Run::new().add_text(i.to_string()),
            RunText::Note(g) => {
                let mut r = d::Run::new().add_text(g.to_string());
                r.run_property = r.run_property.vert_align(d::VertAlignType::SuperScript);
                r
            }
            RunText::Error => d::Run::new().add_text("??").color("FF0000"),
        };
        if run.font.mono {
            r = r.fonts(run_fonts(&font_name(&style.fonts.mono)));
            if let Some(bg) = style.mono_bg {
                r = r.shading(d::Shading::new().shd_type(d::ShdType::Clear).color("auto").fill(bg.to_hex_tag().trim_start_matches('#')));
            }
        }
        if run.font.bold {
            r = r.bold();
        }
        if run.font.italic {
            r = r.italic();
        }
        if run.strike {
            r = r.strike();
        }
        let color = run.color.or(match run.link {
            Some(Link::Url(_)) => style.ext_link.color,
            _ => None,
        });
        if let Some(color) = color {
            r = r.color(color.to_hex_tag().trim_start_matches('#'));
        }
        if run.under || matches!(run.link, Some(Link::Url(_))) && style.ext_link.under {
            r = r.underline("single");
        }
        r
    }

    fn block(&self, mut out: d::Docx, block: &Block) -> d::Docx {
        match block {
            Block::Para { kind: ir::ParaKind::Body, runs } => {
                let mut p = d::Paragraph::new();
                for run in runs {
                    p = p.add_run(self.run(run))
                }
                out = out.add_paragraph(p);
            },
            Block::Para { kind: ir::ParaKind::Comment, runs } => todo!(),
            Block::Header { level, number, runs, anchor } => todo!(),
            Block::List(list_items) => todo!(),
            Block::Figure { caption, image, scale, anchor } => todo!(),
            Block::Formula { name, mathml, src, number, anchor } => todo!(),
            Block::Code { caption, lang, lines, anchor } => todo!(),
            Block::Table { caption, cont, aligns, widths, head, body, anchor } => todo!(),
            Block::Notes(note_defs) => todo!(),
        }
        out
    }
}