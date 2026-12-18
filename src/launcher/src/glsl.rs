//! Translate single-pixel Java colour passes to Direct2D matrices or sampled
//! RGB curves. Imported GLSL cannot run on the GPU or open includes.
mod program;
use crate::i18n::t;
use anyhow::{Context, Result, bail, ensure};
pub use program::Program;
use program::{Channel, Graph, PIXEL, ZERO, literal};
use std::collections::HashMap;

type Value = Vec<Channel>; // 1–4 components, or 9 for a column-major mat3

#[cfg_attr(not(test), allow(dead_code))]
pub fn translate(source: &str) -> Result<[f32; 20]> {
    compile(source)?.affine().context(t(
        "This shader requires a color lookup table.",
        "Le shader nécessite une table de couleurs.",
    ))
}

pub fn compile(source: &str) -> Result<Program> {
    ensure!(
        source.len() <= 65536,
        t(
            "The fragment shader exceeds 64 KiB.",
            "Le fragment dépasse 64 Kio."
        )
    );
    let words = tokenize(source.trim_start_matches('\u{feff}'))?;
    let mut parser = Parser {
        words: &words,
        ..Default::default()
    };
    let pixel = parser.fragment()?;
    parser.graph.finish(&pixel)
}

fn tokenize(mut src: &str) -> Result<Vec<&str>> {
    let mut tokens = Vec::new();
    let mut version = false;
    while !src.is_empty() {
        if let Some(comment) = src.strip_prefix("//") {
            src = comment.trim_start_matches(|c| c != '\n' && c != '\r');
            continue;
        }
        if let Some(comment) = src.strip_prefix("/*") {
            let (body, rest) = comment
                .split_once("*/")
                .context(t("Unclosed comment.", "Commentaire non fermé."))?;
            if let Some((key, buffers)) = body.trim().split_once(':')
                && matches!(key.trim(), "DRAWBUFFERS" | "RENDERTARGETS")
            {
                ensure!(
                    buffers.trim() == "0",
                    t(
                        "Only color output 0 is supported.",
                        "Seule la sortie couleur 0 est prise en charge."
                    )
                );
            }
            src = rest;
            continue;
        }
        if let Some(directive) = src.strip_prefix('#') {
            let end = directive.find(['\r', '\n']).unwrap_or(directive.len());
            let line = directive[..end].split("//").next().unwrap_or_default();
            let mut fields = line.split_whitespace();
            ensure!(
                !version && tokens.is_empty() && fields.next() == Some("version"),
                t(
                    "Includes, macros, and conditional directives are not supported here.",
                    "Les inclusions, macros et directives conditionnelles sont incompatibles."
                )
            );
            ensure!(
                fields
                    .next()
                    .is_some_and(|s| s.len() == 3 && s.bytes().all(|c| c.is_ascii_digit()))
                    && matches!(fields.next(), None | Some("core" | "compatibility"))
                    && fields.next().is_none(),
                t("Unrecognized GLSL version.", "Version GLSL non reconnue.")
            );
            src = &directive[end..];
            version = true;
            continue;
        }
        let bytes = src.as_bytes();
        let first = bytes[0];
        let mut len = 1;
        if first.is_ascii_whitespace() {
            src = src.trim_ascii_start();
            continue;
        } else if first.is_ascii_alphabetic() || first == b'_' {
            while bytes
                .get(len)
                .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_')
            {
                len += 1;
            }
        } else if first.is_ascii_digit()
            || (first == b'.' && bytes.get(1).is_some_and(u8::is_ascii_digit))
        {
            while bytes.get(len).is_some_and(u8::is_ascii_digit) {
                len += 1;
            }
            if first != b'.' && bytes.get(len) == Some(&b'.') {
                len += 1;
                while bytes.get(len).is_some_and(u8::is_ascii_digit) {
                    len += 1;
                }
            }
            if matches!(bytes.get(len), Some(b'e' | b'E')) {
                len += 1;
                if matches!(bytes.get(len), Some(b'-' | b'+')) {
                    len += 1;
                }
                while bytes.get(len).is_some_and(u8::is_ascii_digit) {
                    len += 1;
                }
            }
            if matches!(bytes.get(len), Some(b'f' | b'F')) {
                len += 1;
            }
        } else if b"+-*/".contains(&first) && bytes.get(1) == Some(&b'=') {
            len = 2;
        } else {
            ensure!(
                !src.starts_with("++")
                    && !src.starts_with("--")
                    && b"+-*/=;()[]{},.".contains(&first),
                t(
                    "Unsupported GLSL operator or syntax.",
                    "Opérateur ou syntaxe GLSL incompatible."
                )
            );
        }
        ensure!(
            len <= 128 && tokens.len() < 8192,
            t(
                "The fragment shader is too complex.",
                "Fragment trop complexe."
            )
        );
        tokens.push(&src[..len]);
        src = &src[len..];
    }
    Ok(tokens)
}

fn width(ty: &str) -> Option<usize> {
    Some(match ty {
        "float" => 1,
        "vec2" => 2,
        "vec3" => 3,
        "vec4" => 4,
        "mat3" => 9,
        _ => return None,
    })
}

fn construct(n: usize, args: Vec<Value>) -> Result<Value> {
    if args.len() == 1 {
        if args[0].len() == 1 {
            let v = args[0][0];
            return Ok(if n == 9 {
                vec![v, ZERO, ZERO, ZERO, v, ZERO, ZERO, ZERO, v]
            } else {
                vec![v; n]
            });
        }
        if args[0].len() <= 4 && args[0].len() >= n {
            return Ok(args[0][..n].to_vec());
        }
    }
    let result: Value = args.into_iter().flatten().collect();
    ensure!(
        result.len() == n,
        t(
            "Incorrect number of components.",
            "Nombre de composantes incorrect."
        )
    );
    Ok(result)
}

fn channels(pattern: &str, len: usize) -> Result<Vec<usize>> {
    ensure!(
        len <= 4 && (1..=4).contains(&pattern.len()),
        t(
            "Invalid channel selection.",
            "Sélection de canaux incorrecte."
        )
    );
    let alphabet = ["rgba", "xyzw", "stpq"]
        .into_iter()
        .find(|a| pattern.chars().all(|c| a[..len].contains(c)))
        .context(t("Unknown color channel.", "Canal de couleur inconnu."))?;
    Ok(pattern.chars().filter_map(|c| alphabet.find(c)).collect())
}

struct Binding {
    data: Value,
    written: u16,
    immutable: bool,
}

impl Binding {
    fn new(n: usize) -> Self {
        Self {
            data: vec![ZERO; n],
            written: 0,
            immutable: false,
        }
    }

    fn read(&self) -> Result<Value> {
        ensure!(
            self.written == (1 << self.data.len()) - 1,
            t(
                "Incomplete color or variable.",
                "Couleur ou variable incomplète."
            )
        );
        Ok(self.data.clone())
    }
}

#[derive(Default)]
struct Parser<'s> {
    graph: Graph,
    words: &'s [&'s str],
    vars: HashMap<&'s str, Binding>,
    sampler: Option<&'s str>,
    coord: Option<&'s str>,
    output: Option<&'s str>,
    sampled: bool,
}

impl<'s> Parser<'s> {
    fn peek(&self) -> &'s str {
        self.words.first().copied().unwrap_or("")
    }

    fn take(&mut self) -> Result<&'s str> {
        let (&head, tail) = self.words.split_first().context(t(
            "Incomplete GLSL fragment shader.",
            "Fragment GLSL incomplet.",
        ))?;
        self.words = tail;
        Ok(head)
    }

    fn eat(&mut self, word: &str) -> bool {
        if self.peek() != word {
            return false;
        }
        self.words = &self.words[1..];
        true
    }

    fn expect(&mut self, word: &str) -> Result<()> {
        ensure!(
            self.eat(word),
            crate::trf!(
                "Invalid syntax. Expected “{word}”.",
                "Syntaxe incompatible. Élément attendu « {word} »."
            )
        );
        Ok(())
    }

    fn identifier(&mut self) -> Result<&'s str> {
        let name = self.take()?;
        ensure!(
            (name.as_bytes()[0].is_ascii_alphabetic() || name.starts_with('_'))
                && !name.starts_with("gl_")
                && width(name).is_none()
                && !matches!(
                    name,
                    "if" | "for"
                        | "while"
                        | "do"
                        | "discard"
                        | "return"
                        | "main"
                        | "void"
                        | "out"
                        | "in"
                        | "uniform"
                        | "const"
                )
                && !self.vars.contains_key(name)
                && self.sampler != Some(name)
                && self.coord != Some(name),
            t(
                "Invalid or duplicate variable name.",
                "Nom de variable incorrect ou déjà déclaré."
            )
        );
        ensure!(
            self.vars.len() < 256,
            t("Too many variables.", "Trop de variables.")
        );
        Ok(name)
    }

    fn fragment(&mut self) -> Result<Value> {
        while !self.eat("void") {
            if self.eat("layout") {
                self.expect("(")?;
                self.expect("location")?;
                self.expect("=")?;
                self.expect("0")?;
                self.expect(")")?;
                ensure!(
                    self.peek() == "out",
                    t(
                        "Only color output 0 is supported.",
                        "Seule la sortie couleur 0 est prise en charge."
                    )
                );
            }
            match self.take()? {
                "uniform" => {
                    ensure!(
                        self.eat("sampler2D") && self.sampler.is_none(),
                        t(
                            "Only one color sampler2D is supported. Depth and dynamic uniforms are unavailable.",
                            "Un seul sampler2D de couleur est accepté. Profondeur et uniformes dynamiques incompatibles."
                        )
                    );
                    let name = self.identifier()?;
                    ensure!(
                        matches!(
                            name,
                            "colortex0"
                                | "gcolor"
                                | "DiffuseSampler"
                                | "InSampler"
                                | "MainSampler"
                                | "Sampler0"
                        ),
                        crate::trf!(
                            "“{name}” is not the main color texture.",
                            "La texture « {name} » ne correspond pas à la couleur principale."
                        )
                    );
                    self.sampler = Some(name);
                }
                "varying" | "in" => {
                    self.expect("vec2")?;
                    let name = self.identifier()?;
                    ensure!(
                        self.coord.is_none()
                            && matches!(name, "texcoord" | "texCoord" | "uv" | "vTexCoord"),
                        t(
                            "Use texcoord, texCoord, vTexCoord, or uv for the main texture coordinates.",
                            "Utilise les coordonnées principales texcoord, texCoord, vTexCoord ou uv."
                        )
                    );
                    self.coord = Some(name);
                }
                "out" => {
                    self.expect("vec4")?;
                    ensure!(
                        self.output.is_none(),
                        t(
                            "Multiple color outputs are not supported.",
                            "Plusieurs sorties de couleur incompatibles."
                        )
                    );
                    let name = self.identifier()?;
                    self.output = Some(name);
                    self.vars.insert(name, Binding::new(4));
                }
                "const" => self.declare(true)?,
                name => bail!(crate::trf!(
                    "Unsupported GLSL declaration “{name}”. Choose a single final color pass.",
                    "Déclaration GLSL « {name} » incompatible. Choisis une seule passe de couleur finale."
                )),
            }
            self.expect(";")?;
        }
        self.expect("main")?;
        self.expect("(")?;
        self.eat("void");
        self.expect(")")?;
        self.expect("{")?;
        while !self.eat("}") {
            if self.eat("return") {
                self.expect(";")?;
                self.expect("}")?;
                break;
            }
            if self.eat("const") {
                self.declare(true)?;
            } else if width(self.peek()).is_some() {
                self.declare(false)?;
            } else {
                self.assign()?;
            }
            self.expect(";")?;
        }
        ensure!(
            self.words.is_empty(),
            t(
                "Multiple functions or passes in one fragment shader are not supported.",
                "Plusieurs fonctions ou passes incompatibles."
            )
        );
        ensure!(
            self.sampled,
            t(
                "This shader does not sample the game color.",
                "Aucune lecture de la couleur du jeu."
            )
        );
        let output = self
            .output
            .context(t("Missing color output.", "Sortie couleur manquante."))?;
        self.vars[output].read()
    }

    fn declare(&mut self, immutable: bool) -> Result<()> {
        let n = width(self.take()?).context(t(
            "Unsupported variable type.",
            "Type de variable incompatible.",
        ))?;
        let name = self.identifier()?;
        let mut var = Binding::new(n);
        if self.eat("=") {
            var.data = self.expression(0, 0)?;
            ensure!(
                var.data.len() == n,
                crate::trf!(
                    "Incorrect size for “{name}”.",
                    "Dimension incorrecte pour « {name} »."
                )
            );
            var.written = (1 << n) - 1;
        }
        if immutable {
            ensure!(
                var.written != 0 && var.data.iter().all(Channel::constant),
                t("Invalid GLSL constant.", "Constante GLSL incorrecte.")
            );
            var.immutable = true;
        }
        self.vars.insert(name, var);
        Ok(())
    }

    fn assign(&mut self) -> Result<()> {
        let name = self.take()?;
        ensure!(
            !matches!(
                name,
                "if" | "else" | "switch" | "while" | "for" | "do" | "discard"
            ),
            t(
                "Conditions, loops, and pixel discards are not supported.",
                "Les conditions, boucles et suppressions de pixels sont incompatibles."
            )
        );
        if matches!(name, "gl_FragData" | "gl_FragColor") {
            if name == "gl_FragData" {
                self.index_zero()?;
            }
            ensure!(
                *self.output.get_or_insert(name) == name,
                t(
                    "Multiple color outputs are not supported.",
                    "Plusieurs sorties de couleur incompatibles."
                )
            );
            self.vars.entry(name).or_insert_with(|| Binding::new(4));
        }
        let n = self
            .vars
            .get(name)
            .with_context(|| {
                crate::trf!(
                    "Unknown variable “{name}”.",
                    "Variable « {name} » inconnue."
                )
            })?
            .data
            .len();
        let indices = if self.eat(".") {
            channels(self.take()?, n)?
        } else {
            (0..n).collect()
        };
        let op = self.take()?;
        ensure!(
            matches!(op, "=" | "+=" | "-=" | "*=" | "/="),
            t("Unsupported assignment.", "Affectation incompatible.")
        );
        let mut value = self.expression(0, 0)?;
        let var = self
            .vars
            .get_mut(name)
            .context(t("Unknown variable.", "Variable inconnue."))?;
        ensure!(
            !var.immutable,
            t(
                "Cannot modify a constant.",
                "Impossible de modifier une constante."
            )
        );
        let mut mask = 0u16;
        for &i in &indices {
            ensure!(
                mask & (1 << i) == 0,
                t(
                    "A channel was assigned more than once.",
                    "Même canal modifié plusieurs fois."
                )
            );
            mask |= 1 << i;
        }
        if op != "=" {
            ensure!(
                var.written & mask == mask,
                t("Uninitialized variable.", "Variable non initialisée.")
            );
            let old = indices.iter().map(|&i| var.data[i]).collect();
            value = self.graph.binary(&op[..1], old, value)?;
            finite(&value)?;
        }
        ensure!(
            value.len() == indices.len(),
            crate::trf!(
                "Mismatched dimensions for “{name}”.",
                "Dimensions incompatibles pour « {name} »."
            )
        );
        var.written |= mask;
        for (i, c) in indices.into_iter().zip(value) {
            var.data[i] = c;
        }
        Ok(())
    }

    fn index_zero(&mut self) -> Result<()> {
        self.expect("[")?;
        ensure!(
            self.eat("0"),
            t(
                "Only the first color is supported.",
                "Seule la première couleur est prise en charge."
            )
        );
        self.expect("]")
    }

    fn sample(&mut self) -> Result<Value> {
        ensure!(
            Some(self.take()?) == self.sampler,
            t(
                "Only the main color texture is supported.",
                "Texture différente de la couleur principale."
            )
        );
        self.expect(",")?;
        let coord = self.take()?;
        if coord == "gl_TexCoord" {
            self.index_zero()?;
            self.expect(".")?;
            self.xy()?;
        } else {
            ensure!(
                Some(coord) == self.coord,
                t(
                    "Unsupported texture coordinates.",
                    "Coordonnées de texture incompatibles."
                )
            );
            if self.eat(".") {
                self.xy()?;
            }
        }
        ensure!(
            self.eat(")"),
            t(
                "Sampling offsets, blur, and levels of detail are not supported.",
                "Échantillonnage décalé, flou et niveaux de détail incompatibles."
            )
        );
        self.sampled = true;
        Ok(PIXEL.to_vec())
    }

    fn xy(&mut self) -> Result<()> {
        ensure!(
            matches!(self.take()?, "xy" | "st"),
            t(
                "Modified texture coordinates are not supported.",
                "Coordonnées de texture modifiées."
            )
        );
        Ok(())
    }

    fn call(&mut self, name: &str, depth: u8) -> Result<Value> {
        if matches!(name, "texture2D" | "texture") {
            return self.sample();
        }
        let mut args = Vec::new();
        loop {
            ensure!(
                args.len() < 9,
                t("Too many arguments.", "Trop d’arguments.")
            );
            args.push(self.expression(0, depth)?);
            if self.eat(")") {
                break;
            }
            self.expect(",")?;
        }
        if let Some(n) = width(name) {
            return construct(n, args);
        }
        match (name, args.as_slice()) {
            ("dot", [x, y]) => Ok(vec![self.graph.dot(x, y)?]),
            ("mix", [a, b, factor]) => {
                ensure!(
                    a.len() == b.len()
                        && a.len() <= 4
                        && (factor.len() == 1 || factor.len() == a.len()),
                    t(
                        "Mismatched dimensions for mix.",
                        "Dimensions incompatibles pour mix."
                    )
                );
                let diff = self.graph.binary("-", b.clone(), a.clone())?;
                let scaled = self.graph.binary("*", diff, factor.clone())?;
                self.graph.binary("+", a.clone(), scaled)
            }
            ("length", [x]) => {
                let squared = self.graph.dot(x, x)?;
                self.graph.function("sqrt", &[vec![squared]])
            }
            _ => self.graph.function(name, &args),
        }
    }

    fn expression(&mut self, min: u8, depth: u8) -> Result<Value> {
        ensure!(
            depth < 24,
            t(
                "This GLSL expression is nested too deeply.",
                "Expression GLSL trop imbriquée."
            )
        );
        let mut out = match self.take()? {
            "(" => {
                let v = self.expression(0, depth + 1)?;
                self.expect(")")?;
                v
            }
            "+" => self.expression(3, depth + 1)?,
            "-" => {
                let terms = self.expression(3, depth + 1)?;
                self.graph.binary("-", vec![ZERO], terms)?
            }
            s if s.as_bytes()[0].is_ascii_digit() || s.starts_with('.') => {
                let n = s
                    .trim_end_matches(['f', 'F'])
                    .parse::<f32>()
                    .context(t("Invalid GLSL number.", "Nombre GLSL incorrect."))?;
                vec![literal(n)]
            }
            name if self.eat("(") => self.call(name, depth + 1)?,
            name => self
                .vars
                .get(name)
                .with_context(|| {
                    crate::trf!(
                        "Unknown variable “{name}”.",
                        "Variable « {name} » inconnue."
                    )
                })?
                .read()?,
        };
        finite(&out)?;
        while self.eat(".") {
            out = channels(self.take()?, out.len())?
                .into_iter()
                .map(|i| out[i])
                .collect();
        }
        loop {
            let priority = match self.peek() {
                "+" | "-" => 1,
                "*" | "/" => 2,
                _ => break,
            };
            if priority < min {
                break;
            }
            let op = self.take()?;
            let right = self.expression(priority + 1, depth + 1)?;
            out = self.graph.binary(op, out, right)?;
            finite(&out)?;
        }
        Ok(out)
    }
}

fn finite(value: &Value) -> Result<()> {
    ensure!(
        value.iter().all(Channel::finite),
        t(
            "Color correction produced a non-finite value.",
            "Correction de couleur non finie."
        )
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render(matrix: [f32; 20], input: [f32; 4]) -> [f32; 4] {
        std::array::from_fn(|c| {
            (0..4).fold(matrix[16 + c], |s, i| s + input[i] * matrix[i * 4 + c])
        })
    }

    fn program(body: &str) -> String {
        format!(
            "uniform sampler2D colortex0; in vec2 texcoord; out vec4 result;
        void main(){{ vec4 c=texture(colortex0, texcoord); {body} }}"
        )
    }

    #[test]
    fn legacy_fragment_preserves_target_alpha() -> Result<()> {
        let m = translate(
            "\u{feff}#version 120\r\n // Éclairage
            uniform sampler2D gcolor;
            varying vec2 texcoord;
            void main(void) {
                vec4 c = texture2D(gcolor, texcoord);
                gl_FragColor = vec4(1.0 - c.rgb, c.a);
            }",
        )?;
        assert_eq!(render(m, [1., 0.25, 0., 0.5]), [0., 0.75, 1., 0.5]);
        let old = translate(
            "/* DRAWBUFFERS:0 */
            uniform sampler2D DiffuseSampler;
            void main() {
                gl_FragData[0].rgb = texture2D(DiffuseSampler, gl_TexCoord[0].st).zyx;
                gl_FragData[0].a = 1.;
            }",
        )?;
        assert_eq!(render(old, [1., 0.25, 0., 0.5]), [0., 0.25, 1., 0.5]);
        Ok(())
    }

    #[test]
    fn java_colour_pass_matches_dot_and_mix() -> Result<()> {
        let m = translate(
            "#version 330 core
            uniform sampler2D colortex0;
            in vec2 texCoord;
            layout(location = 0) out vec4 fragColor;
            const vec3 luma = vec3(0.2126,0.7152,0.0722);
            void main() {
                vec3 c = texture(colortex0, texCoord).rgb;
                float l = dot(c, luma);
                c = mix(vec3(l), c, .75);
                fragColor = vec4(c * vec3(1.04, 1.0, 0.92), 1.0);
            }",
        )?;
        for i in 0..=100 {
            let r = i as f32 * 0.01;
            let col = [r, 1. - r, 0.5, 1.];
            let l = col[0] * 0.2126 + col[1] * 0.7152 + col[2] * 0.0722;
            let out = render(m, col);
            for (k, factor) in [1.04, 1.0, 0.92].into_iter().enumerate() {
                assert!((out[k] - (l * 0.25 + col[k] * 0.75) * factor).abs() < 1e-6);
            }
        }
        Ok(())
    }

    #[test]
    fn column_major_mat3_and_vector_products() -> Result<()> {
        for (expr, expected) in [
            ("m*c.rgb", [2., 3., 1., 1.]),
            ("c.rgb*m", [3., 1., 2., 1.]),
            ("m*m*c.rgb", [3., 1., 2., 1.]),
            ("mat3(1.)*c.rgb", [1., 2., 3., 1.]),
        ] {
            let m = translate(&program(&format!(
                "const mat3 m = mat3(0.,0.,1.,1.,0.,0.,0.,1.,0.);
                result = vec4({expr},1.);"
            )))?;
            assert_eq!(render(m, [1., 2., 3., 1.]), expected);
        }
        Ok(())
    }

    #[test]
    fn compound_swizzles_precedence_and_offsets() -> Result<()> {
        let m = translate(&program(
            "c.rg = c.gr; c.b -= 1e-1 * (3.0 - 0.5);
            c.rgb /= vec3(2.,1.,4.);
            c.r += -0.5f + 2. * .5;
            result = c; return;",
        ))?;
        assert_eq!(render(m, [0.25, 0.5, 0.75, 1.]), [0.75, 0.25, 0.125, 1.]);
        Ok(())
    }

    #[test]
    fn rejects_non_affine_expressions_and_malformed_sources() {
        for code in [
            "result = c*c;",
            "result = c/c;",
            "result = pow(c,vec4(0.2));",
            "result = mix(c,vec4(1.),c.r);",
            "result = vec4(c.rgb,0.5);",
            "result = c / 0.0;",
            "result = vec4(c.rgb*1e40,1.0);",
            "result = vec4(c.rgb*17.0,1.0);",
            "result = texture(colortex0, texcoord + vec2(0.1));",
            "result = texture(colortex0, texcoord.yx);",
            "result = texture(depthtex0,texcoord);",
            "result = texture(colortex1,texcoord);",
            "result = c; discard;",
            "if(c.r>0.) result = c;",
            "result = c; gl_FragData[0] = c;",
            "result = c; } void other(){",
            "result.rgb = c.rgb;",
            "result = c; result.rr = c.rg;",
            "result = c.ryba;",
            "float x; result = c+x;",
            "result = vec3(c);",
            "result = c; /*",
            "result = c; #include \"file\"",
        ] {
            assert!(translate(&program(code)).is_err(), "{code}");
        }
        for prefix in [
            "#define X 3\n",
            "#extension GL_ARB : require\n",
            "uniform float t;",
            "/* RENDERTARGETS: 0,1 */",
            "uniform sampler2D depthtex0;",
            "⚠",
        ] {
            assert!(translate(&format!("{prefix}{}", program("result=c;"))).is_err());
        }
    }

    #[test]
    fn rejects_oversized_and_deeply_nested_input_without_recursing_unboundedly() {
        for code in [
            " ".repeat(65537),
            "+ ".repeat(9000),
            "a".repeat(129),
            program(&format!(
                "result = {}c{};",
                "(".repeat(3000),
                ")".repeat(3000)
            )),
            program(&format!("result = {}c;", "- ".repeat(3000))),
            program(&format!(
                "{} result = c;",
                (0..300)
                    .map(|i| format!("float f{i}=0.;"))
                    .collect::<String>()
            )),
        ] {
            assert!(translate(&code).is_err());
        }
    }

    #[test]
    fn nonlinear_composite_matches_reference_on_a_17_cubed_grid() -> Result<()> {
        let source = "#version 120
          /* DRAWBUFFERS:0 */
          varying vec2 texcoord;
          uniform sampler2D gcolor;
          const float exposure = exp2(0.5);
          void main(){
            vec3 c = texture2D(gcolor,texcoord).rgb;
            vec3 y = pow(max(c, 0.0), vec3(2.2)) * exposure;
            vec3 mapped = y/(1.0+y);
            float highlight = smoothstep(0.2,0.8,dot(c,vec3(0.25,0.5,0.25)));
            vec3 result = mix(sqrt(mapped), 1.0-exp(-y), highlight);
            gl_FragData[0]=vec4(clamp(result,0.0,1.0),1.0);
          }";
        let shader = compile(source)?;
        assert!(shader.affine().is_none());
        for i in 0..17 * 17 * 17 {
            let input = [i % 17, i / 17 % 17, i / (17 * 17)].map(|n| n as f32 / 16.);
            let [r, g, b] = input;
            let t = (((r + 2. * g + b) * 0.25 - 0.2) / 0.6).clamp(0., 1.);
            let blend = t * t * (3. - 2. * t);
            let expected = input.map(|v| {
                let y = v.powf(2.2) * 2.0_f32.sqrt();
                (y / (1. + y)).sqrt() * (1. - blend) + (1. - (-y).exp()) * blend
            });
            for (actual, reference) in shader.eval(input)?.into_iter().zip(expected) {
                assert!((actual - reference).abs() < 2e-6);
            }
        }
        Ok(())
    }

    #[test]
    fn dead_channels_are_removed_and_live_channels_cannot_read_alpha() -> Result<()> {
        let p = compile(&program(
            "float unused=1.0/c.a; vec4 d=abs(c-0.5);
            vec3 v=min(d.bgr*d.rgb,0.2); result=vec4(v, c.a);",
        ))?;
        assert_eq!(p.eval([0., 0.5, 1.])?, [0.2, 0., 0.2]);
        for source in [
            "result=vec4(c.aaa,1.);",
            "result=vec4(c.rgb*sqrt(c.a),1.);",
            "result=vec4(c.rga,1.);",
            "result=vec4(c.rgb,c.b);",
        ] {
            assert!(compile(&program(source)).is_err(), "{source}");
        }
        Ok(())
    }

    #[test]
    fn constants_fold_and_affine_output_agrees_with_direct2d() -> Result<()> {
        let shader = compile(&program(
            "const float exposure=exp2(-1.);
            vec3 v=c.rgb*exposure + vec3(log(1.), sqrt(0.25), 0.);
            result=vec4(v.bgr,1.);",
        ))?;
        let matrix = shader.affine().unwrap();
        let rgb = [0.6, 0.1, 0.3];
        let reference = render(matrix, [rgb[0], rgb[1], rgb[2], 1.]);
        assert_eq!(shader.eval(rgb)?, reference[..3]);
        assert_eq!(shader.eval(rgb)?, [0.15, 0.55, 0.3]);
        Ok(())
    }

    #[test]
    fn invalid_math_and_invalid_arguments_are_refused() -> Result<()> {
        for expr in [
            "pow(c.r,-1.)",
            "pow(c.r-1.,2.)",
            "log2(c.r)",
            "sqrt(-c.b)",
            "inversesqrt(c.r)",
            "exp(c.b*1000.)",
            "c.g/c.r",
            "mod(c.b,c.r)",
            "clamp(c.g,c.b,c.r)",
            "smoothstep(c.b,c.r,c.g)",
        ] {
            let shader = compile(&program(&format!("result=vec4(vec3({expr}),1.);")))?;
            assert!(shader.eval([0., 0.5, 1.]).is_err(), "{expr}");
        }
        for expr in [
            "clamp(c.rgb,0.0)",
            "smoothstep(vec2(0.),1.,c.rgb)",
            "sqrt(c.rgb,1.)",
            "pow(c.rgb,c.rr)",
            "sin(mat3(1.0))",
            "normalize(c.rgb)",
        ] {
            assert!(compile(&program(&format!("result=vec4({expr},1.);"))).is_err());
        }
        let p = compile(&program("result=c;"))?;
        assert!(p.eval([0., f32::NAN, 0.]).is_err());
        Ok(())
    }

    #[test]
    fn repeated_operands_use_bounded_linear_work() -> Result<()> {
        let repeated = |n| program(&format!("{} result=c;", "c.rgb*=c.rgb;".repeat(n)));
        let p = compile(&repeated(170))?;
        assert_eq!(p.eval([1., 0.5, 0.])?, [1., 0., 0.]);
        assert!(compile(&repeated(171)).is_err());
        Ok(())
    }
}
