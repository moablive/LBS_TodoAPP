//! Gráfico de barras em SVG rasterizado para PNG (equivale a `utils/chart.ts`,
//! que usava sharp/libvips; aqui `resvg` em Rust puro, com as fontes DejaVu do sistema).

use resvg::{tiny_skia, usvg};
use std::sync::{Arc, OnceLock};

pub struct Slice {
    pub name: String,
    pub value: f64,
    pub color: Option<String>,
}

/// Paleta de fallback quando a categoria não tem cor definida no MoneyAPP.
const PALETTE: [&str; 10] = [
    "#4e79a7", "#f28e2b", "#e15759", "#76b7b2", "#59a14f", "#edc948", "#b07aa1", "#ff9da7", "#9c755f", "#bab0ac",
];

fn escape_xml(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '&' => o.push_str("&amp;"),
            '\'' => o.push_str("&apos;"),
            '"' => o.push_str("&quot;"),
            _ => o.push(c),
        }
    }
    o
}

/// Valor em reais no formato do gráfico: "R$ 1234,50".
fn valor_br(v: f64) -> String {
    format!("R$ {:.2}", v).replace('.', ",")
}

/// Monta o SVG (separado do render para ser testável). `None` sem dados.
pub fn build_svg(slices: &[Slice], title: &str) -> Option<String> {
    let data: Vec<&Slice> = slices.iter().filter(|s| s.value >= 0.0).collect();
    if data.is_empty() {
        return None;
    }
    let total: f64 = data.iter().map(|s| s.value).sum();
    let max_val = data.iter().map(|s| s.value).fold(f64::MIN, f64::max);

    let (bar_h, bar_gap, margin_top, margin_bottom, margin_left, margin_right) = (40.0, 30.0, 80.0, 20.0, 20.0, 20.0);
    let w = 600.0;
    let h = margin_top + data.len() as f64 * (bar_h + bar_gap) + margin_bottom;
    let plot_w = w - margin_left - margin_right;

    let mut el: Vec<String> = Vec::new();
    let mut y = margin_top;
    for (i, s) in data.iter().enumerate() {
        let pct = if total > 0.0 {
            format!("{:.1}%", s.value / total * 100.0)
        } else {
            String::new()
        };
        let pct_text = if pct.is_empty() {
            String::new()
        } else {
            format!(" ({pct})")
        };
        let bar_w = if max_val > 0.0 { s.value / max_val * plot_w } else { 0.0 };
        let fill = match &s.color {
            Some(c) if c.starts_with('#') => c.clone(),
            _ => PALETTE[i % PALETTE.len()].to_string(),
        };
        el.push(format!(
            "<text x=\"{margin_left}\" y=\"{}\" font-family=\"DejaVu Sans, Arial, sans-serif\" font-size=\"16\" fill=\"#222222\" font-weight=\"bold\">{} — {}{}</text>",
            y - 8.0,
            escape_xml(&s.name),
            valor_br(s.value),
            pct_text
        ));
        el.push(format!(
            "<rect x=\"{margin_left}\" y=\"{y}\" width=\"{}\" height=\"{bar_h}\" rx=\"4\" fill=\"{}\" />",
            bar_w.max(2.0),
            escape_xml(&fill)
        ));
        y += bar_h + bar_gap;
    }

    Some(format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}\" height=\"{h}\" viewBox=\"0 0 {w} {h}\">\n  <rect width=\"{w}\" height=\"{h}\" fill=\"#ffffff\" />\n  <text x=\"{}\" y=\"40\" text-anchor=\"middle\" font-family=\"DejaVu Sans, Arial, sans-serif\" font-size=\"24\" font-weight=\"bold\" fill=\"#111111\">{}</text>\n  {}\n</svg>",
        w / 2.0,
        escape_xml(title),
        el.join("\n  ")
    ))
}

fn fontdb() -> Arc<usvg::fontdb::Database> {
    static DB: OnceLock<Arc<usvg::fontdb::Database>> = OnceLock::new();
    DB.get_or_init(|| {
        let mut db = usvg::fontdb::Database::new();
        db.load_system_fonts();
        db.set_sans_serif_family("DejaVu Sans");
        Arc::new(db)
    })
    .clone()
}

/// Rasteriza o SVG em PNG.
pub fn svg_to_png(svg: &str) -> anyhow::Result<Vec<u8>> {
    let opt = usvg::Options {
        fontdb: fontdb(),
        ..Default::default()
    };
    let tree = usvg::Tree::from_str(svg, &opt)?;
    let size = tree.size().to_int_size();
    let mut pixmap =
        tiny_skia::Pixmap::new(size.width(), size.height()).ok_or_else(|| anyhow::anyhow!("pixmap vazio"))?;
    resvg::render(&tree, tiny_skia::Transform::identity(), &mut pixmap.as_mut());
    Ok(pixmap.encode_png()?)
}

/// Gráfico PNG (ou `None` se não há dados).
pub fn render_chart_png(slices: &[Slice], title: &str) -> anyhow::Result<Option<Vec<u8>>> {
    match build_svg(slices, title) {
        Some(svg) => Ok(Some(svg_to_png(&svg)?)),
        None => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(n: &str, v: f64, c: Option<&str>) -> Slice {
        Slice {
            name: n.into(),
            value: v,
            color: c.map(String::from),
        }
    }

    #[test]
    fn sem_dados_nao_gera() {
        assert!(build_svg(&[], "x").is_none());
        assert!(build_svg(&[s("neg", -1.0, None)], "x").is_none());
    }

    #[test]
    fn svg_tem_percentual_e_escape() {
        let svg = build_svg(&[s("A & B", 75.0, Some("#112233")), s("C", 25.0, None)], "Título <1>").unwrap();
        assert!(svg.contains("A &amp; B — R$ 75,00 (75.0%)"));
        assert!(svg.contains("fill=\"#112233\""));
        assert!(svg.contains("fill=\"#4e79a7\"") || svg.contains("#f28e2b"));
        assert!(svg.contains("Título &lt;1&gt;"));
        assert!(svg.contains("height=\"240\""));
    }

    #[test]
    fn saldo_zerado_sem_percentual() {
        let svg = build_svg(&[s("Z", 0.0, None)], "t").unwrap();
        assert!(svg.contains("Z — R$ 0,00</text>"));
        assert!(svg.contains("width=\"2\""));
    }

    #[test]
    fn png_valido() {
        let png = render_chart_png(
            &[s("Mercado", 120.5, None), s("Casa", 80.0, Some("#e15759"))],
            "Relatório de Despesa",
        )
        .unwrap()
        .unwrap();
        assert_eq!(&png[..8], &[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]);
        assert!(png.len() > 1000);
    }
}
