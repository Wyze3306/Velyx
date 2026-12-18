//! Compile to a straight-line scalar program. Affine expressions stay folded
//! as (r, g, b, a, offset) coefficients. Later operations may only refer to
//! previously assigned slots, so repeated use never re-evaluates a subtree.
use super::Value;
use crate::i18n::t;
use anyhow::{Result, bail, ensure};

const LIMIT: usize = 512;

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Channel {
    Linear([f32; 5]),
    Slot(usize),
}

pub(super) const ZERO: Channel = literal(0.);
pub(super) const ONE: Channel = literal(1.);
pub(super) const PIXEL: [Channel; 4] = [
    Channel::Linear([1., 0., 0., 0., 0.]),
    Channel::Linear([0., 1., 0., 0., 0.]),
    Channel::Linear([0., 0., 1., 0., 0.]),
    Channel::Linear([0., 0., 0., 1., 0.]),
];

pub(super) const fn literal(c: f32) -> Channel {
    Channel::Linear([0., 0., 0., 0., c])
}

impl Channel {
    fn number(self) -> Option<f32> {
        match self {
            Self::Linear([0., 0., 0., 0., v]) => Some(v),
            _ => None,
        }
    }

    pub(super) fn constant(&self) -> bool {
        self.number().is_some()
    }

    pub(super) fn finite(&self) -> bool {
        match self {
            Self::Linear(v) => v.iter().all(|c| c.is_finite()),
            Self::Slot(_) => true,
        }
    }

    #[inline]
    fn read(self, rgb: [f32; 3], slot: &[f32; LIMIT]) -> f32 {
        match self {
            Self::Linear([r, g, b, _, offset]) => r * rgb[0] + g * rgb[1] + b * rgb[2] + offset,
            Self::Slot(i) => slot[i],
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum Op {
    Add,
    Sub,
    Mul,
    Div,
    Pow,
    Abs,
    Min,
    Max,
    Clamp,
    Smooth,
    Step,
    Sqrt,
    InvSqrt,
    Log,
    Log2,
    Exp,
    Exp2,
    Sign,
    Floor,
    Ceil,
    Fract,
    Mod,
    Sin,
    Cos,
    Tan,
    Tanh,
}

impl Op {
    fn function(name: &str) -> Result<(Self, usize)> {
        Ok(match name {
            "pow" => (Self::Pow, 2),
            "abs" => (Self::Abs, 1),
            "min" => (Self::Min, 2),
            "max" => (Self::Max, 2),
            "clamp" => (Self::Clamp, 3),
            "smoothstep" => (Self::Smooth, 3),
            "step" => (Self::Step, 2),
            "sqrt" => (Self::Sqrt, 1),
            "inversesqrt" => (Self::InvSqrt, 1),
            "log" => (Self::Log, 1),
            "log2" => (Self::Log2, 1),
            "exp" => (Self::Exp, 1),
            "exp2" => (Self::Exp2, 1),
            "sign" => (Self::Sign, 1),
            "floor" => (Self::Floor, 1),
            "ceil" => (Self::Ceil, 1),
            "fract" => (Self::Fract, 1),
            "mod" => (Self::Mod, 2),
            "sin" => (Self::Sin, 1),
            "cos" => (Self::Cos, 1),
            "tan" => (Self::Tan, 1),
            "tanh" => (Self::Tanh, 1),
            _ => bail!(crate::trf!(
                "Unsupported color function “{name}”.",
                "Fonction de couleur « {name} » incompatible."
            )),
        })
    }

    fn apply(self, [x, y, z]: [f32; 3]) -> Result<f32> {
        // Do not let an undefined GLSL input silently become a valid LUT entry.
        let result = match self {
            Self::Add => x + y,
            Self::Sub => x - y,
            Self::Mul => x * y,
            Self::Div => x / y,
            Self::Pow if x >= 0. && (x != 0. || y > 0.) => x.powf(y),
            Self::Abs => x.abs(),
            Self::Min => x.min(y),
            Self::Max => x.max(y),
            Self::Clamp if y <= z => x.clamp(y, z),
            Self::Smooth if x < y => {
                let t = ((z - x) / (y - x)).clamp(0., 1.);
                t * t * (3. - 2. * t)
            }
            Self::Step => {
                if y < x {
                    0.
                } else {
                    1.
                }
            }
            Self::Sqrt => x.sqrt(),
            Self::InvSqrt => x.sqrt().recip(),
            Self::Log => x.ln(),
            Self::Log2 => x.log2(),
            Self::Exp => x.exp(),
            Self::Exp2 => x.exp2(),
            Self::Sign => {
                if x == 0. {
                    0.
                } else {
                    x.signum()
                }
            }
            Self::Floor => x.floor(),
            Self::Ceil => x.ceil(),
            Self::Fract => x - x.floor(),
            Self::Mod => x - y * (x / y).floor(),
            Self::Sin => x.sin(),
            Self::Cos => x.cos(),
            Self::Tan => x.tan(),
            Self::Tanh => x.tanh(),
            _ => bail!(t(
                "Invalid input range or limits in color correction.",
                "Domaine ou bornes invalides dans la correction de couleur."
            )),
        };
        ensure!(
            result.is_finite(),
            t(
                "A color produced a non-finite result.",
                "Une couleur entraîne un résultat non fini."
            )
        );
        Ok(result)
    }
}

#[derive(Debug)]
struct Instruction {
    op: Op,
    args: [Channel; 3],
}

#[derive(Debug)]
pub struct Program {
    ops: Vec<Instruction>,
    rgb: [Channel; 3],
}

impl Program {
    /// Direct2D maps input channels to rows, output channels to columns.
    /// Always preserve the target opacity for a final colour pass.
    pub fn affine(&self) -> Option<[f32; 20]> {
        let mut matrix = [0.; 20];
        matrix[15] = 1.;
        for (col, expr) in self.rgb.iter().enumerate() {
            let Channel::Linear(ch) = expr else {
                return None;
            };
            for (row, &value) in ch.iter().enumerate() {
                matrix[row * 4 + col] = value;
            }
        }
        Some(matrix)
    }

    /// The caller performs the final framebuffer clamp, including between passes.
    pub fn eval(&self, rgb: [f32; 3]) -> Result<[f32; 3]> {
        ensure!(
            rgb.iter().all(|v| v.is_finite()),
            t("Non-finite color input.", "Entrée couleur non finie.")
        );
        let mut slots = [0.; LIMIT];
        for (index, inst) in self.ops.iter().enumerate() {
            let args = inst.args.map(|expr| expr.read(rgb, &slots));
            ensure!(
                args.iter().all(|v| v.is_finite()),
                t(
                    "Non-finite intermediate color.",
                    "Couleur intermédiaire non finie."
                )
            );
            slots[index] = inst.op.apply(args)?;
        }
        let out = self.rgb.map(|expr| expr.read(rgb, &slots));
        ensure!(
            out.iter().all(|v| v.is_finite()),
            t("Non-finite color output.", "Sortie couleur non finie.")
        );
        Ok(out)
    }
}

#[derive(Default)]
pub(super) struct Graph(Vec<Instruction>);

impl Graph {
    pub(super) fn finish(mut self, pixel: &[Channel]) -> Result<Program> {
        ensure!(
            pixel[3] == PIXEL[3] || pixel[3] == ONE,
            t(
                "Changing transparency is not supported.",
                "La modification de la transparence est incompatible."
            )
        );
        let mut rgb = [pixel[0], pixel[1], pixel[2]];
        // Ignore unused channels such as the fourth component of pow(vec4,...).rgb.
        let mut live = [false; LIMIT];
        fn mark(expr: Channel, live: &mut [bool; LIMIT]) -> Result<()> {
            match expr {
                Channel::Slot(i) => live[i] = true,
                Channel::Linear(c) => ensure!(
                    c[3] == 0.,
                    t(
                        "Color cannot depend on transparency.",
                        "La couleur ne peut pas dépendre de la transparence."
                    )
                ),
            }
            Ok(())
        }
        for &expr in &rgb {
            mark(expr, &mut live)?;
        }
        for (i, node) in self.0.iter().enumerate().rev() {
            if live[i] {
                for &expr in &node.args {
                    mark(expr, &mut live)?;
                }
            }
        }
        let mut remap = [0; LIMIT];
        let mut n = 0;
        for i in 0..self.0.len() {
            let node = &mut self.0[i];
            if live[i] {
                for arg in &mut node.args {
                    if let Channel::Slot(s) = arg {
                        *s = remap[*s];
                    }
                }
                remap[i] = n;
                self.0.swap(i, n);
                n += 1;
            }
        }
        self.0.truncate(n);
        for ch in &mut rgb {
            if let Channel::Slot(i) = ch {
                *i = remap[*i];
            }
        }
        let result = Program { ops: self.0, rgb };
        if let Some(matrix) = result.affine() {
            ensure!(
                matrix.iter().all(|x| x.abs() <= 16.),
                t(
                    "Color correction exceeds the supported range.",
                    "Correction des couleurs trop forte."
                )
            );
        }
        Ok(result)
    }

    fn emit(&mut self, op: Op, args: [Channel; 3]) -> Result<Channel> {
        if let [Some(a), Some(b), Some(c)] = args.map(Channel::number) {
            return Ok(literal(op.apply([a, b, c])?));
        }
        ensure!(
            self.0.len() < LIMIT,
            crate::trf!(
                "The shader exceeds the limit of {LIMIT} color operations.",
                "Le shader dépasse la limite de {LIMIT} opérations de couleur."
            )
        );
        let id = self.0.len();
        self.0.push(Instruction { op, args });
        Ok(Channel::Slot(id))
    }

    fn pair(&mut self, op: Op, a: Channel, b: Channel) -> Result<Channel> {
        if matches!(op, Op::Div) {
            ensure!(b != ZERO, t("Division by zero.", "Division par zéro."));
        }
        if let (Channel::Linear(x), Channel::Linear(y)) = (a, b) {
            let result = match op {
                Op::Add => std::array::from_fn(|i| x[i] + y[i]),
                Op::Sub => std::array::from_fn(|i| x[i] - y[i]),
                Op::Mul if a.constant() => y.map(|v| v * x[4]),
                Op::Mul if b.constant() => x.map(|v| v * y[4]),
                Op::Div if b.constant() => x.map(|v| v / y[4]),
                _ => return self.emit(op, [a, b, ZERO]),
            };
            ensure!(
                result.iter().all(|v| v.is_finite()),
                t(
                    "Color correction produced a non-finite value.",
                    "Correction de couleur non finie."
                )
            );
            return Ok(Channel::Linear(result));
        }
        self.emit(op, [a, b, ZERO])
    }

    pub(super) fn function(&mut self, name: &str, args: &[Vec<Channel>]) -> Result<Vec<Channel>> {
        let (op, arity) = Op::function(name)?;
        ensure!(
            args.len() == arity,
            crate::trf!(
                "Incorrect number of arguments for {name}.",
                "Nombre d’arguments incompatible pour {name}."
            )
        );
        let width = if matches!(op, Op::Smooth | Op::Step) {
            args[arity - 1].len()
        } else {
            args[0].len()
        };
        ensure!(
            width <= 4 && args.iter().all(|a| a.len() == 1 || a.len() == width),
            crate::trf!(
                "Mismatched dimensions for {name}.",
                "Dimensions incompatibles pour {name}."
            )
        );
        if matches!(op, Op::Smooth) {
            ensure!(
                args[0].len() == args[1].len(),
                t(
                    "The lower and upper bounds have different sizes.",
                    "Bornes de tailles différentes."
                )
            );
        }
        if matches!(op, Op::Clamp) {
            ensure!(
                args[1].len() == args[2].len(),
                t(
                    "The lower and upper bounds have different sizes.",
                    "Bornes de tailles différentes."
                )
            );
        }
        (0..width)
            .map(|i| {
                let mut input = [ZERO; 3];
                for (k, arg) in args.iter().enumerate() {
                    input[k] = arg[i % arg.len()];
                }
                self.emit(op, input)
            })
            .collect()
    }

    pub(super) fn dot(&mut self, x: &[Channel], y: &[Channel]) -> Result<Channel> {
        ensure!(
            x.len() == y.len() && x.len() <= 4,
            t(
                "Mismatched vector sizes.",
                "Vecteurs de dimensions incompatibles."
            )
        );
        let mut sum = ZERO;
        for (&a, &b) in x.iter().zip(y) {
            let product = self.pair(Op::Mul, a, b)?;
            sum = self.pair(Op::Add, sum, product)?;
        }
        Ok(sum)
    }

    pub(super) fn binary(&mut self, op: &str, x: Value, y: Value) -> Result<Value> {
        if op == "*" && (x.len() == 9 || y.len() == 9) && x.len() != 1 && y.len() != 1 {
            // GLSL constructors supply columns. A vector on the left is a row.
            ensure!(
                matches!(x.len(), 3 | 9) && matches!(y.len(), 3 | 9),
                t(
                    "Incompatible matrix product.",
                    "Produit de matrice incompatible."
                )
            );
            let mut result = Vec::new();
            for column in y.as_chunks::<3>().0 {
                for row in 0..x.len() / 3 {
                    let v = [x[row], x[row + x.len() / 3], x[row + 2 * x.len() / 3]];
                    result.push(self.dot(&v, column)?);
                }
            }
            return Ok(result);
        }
        ensure!(
            x.len() == y.len() || x.len() == 1 || y.len() == 1,
            t("Mismatched dimensions.", "Dimensions incompatibles.")
        );
        let mut out = Vec::new();
        for i in 0..x.len().max(y.len()) {
            let (a, b) = (x[i % x.len()], y[i % y.len()]);
            let operation = match op {
                "+" => Op::Add,
                "-" => Op::Sub,
                "*" => Op::Mul,
                "/" => Op::Div,
                _ => bail!(t(
                    "Unsupported operation.",
                    "Opération non prise en charge."
                )),
            };
            out.push(self.pair(operation, a, b)?);
        }
        Ok(out)
    }
}
