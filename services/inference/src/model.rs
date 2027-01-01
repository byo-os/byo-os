//! A model of the family of Llama, as Granite is one, computed with candle. It reads a GGUF file, and says how likely each token is after
//! a text. What is the same as before isn't computed again.

use std::fs::File;
use std::path::Path;

use candle_core::quantized::gguf_file::{Content, Value};
use candle_core::quantized::tokenizer::TokenizerFromGguf;
use candle_core::quantized::{QMatMul, QTensor};
use candle_core::{D, DType, Device, Module, Result, Tensor, bail};
use candle_nn::ops::{silu, softmax_last_dim};
use candle_nn::rotary_emb::rope_i;
use tokenizers::Tokenizer;

/// How many tokens it can look back at. More than a few sentences don't make it better.
pub const MOST_TOKENS: usize = 512;

/// Makes numbers in a layer about equally large.
struct Norm {
    weight: Tensor,
    least: f64,
}

impl Norm {
    fn forward(&self, x: &Tensor) -> Result<Tensor> {
        let size = (x.sqr()?.mean_keepdim(D::Minus1)? + self.least)?.sqrt()?;
        x.broadcast_div(&size)?.broadcast_mul(&self.weight)
    }
}

struct Layer {
    before_attention: Norm,
    query: QMatMul,
    key: QMatMul,
    value: QMatMul,
    attended: QMatMul,
    before_rest: Norm,
    gate: QMatMul,
    up: QMatMul,
    down: QMatMul,
    /// The keys and values of what was computed before
    past: Option<(Tensor, Tensor)>,
}

/// What Granite multiplies things with. For Llama itself, they are 1, and `attention` is what it always is.
struct Scales {
    embedding: f64,
    residual: f64,
    attention: f64,
    logits: f64,
}

struct Heads {
    count: usize,
    /// Several of them can share their keys and values.
    of_keys: usize,
    size: usize,
}

pub struct Model {
    tokenizer: Tokenizer,
    /// What each token stands for, in UTF-8. A token can be a part of a character.
    pieces: Vec<Vec<u8>>,
    end: Option<u32>,
    embedding: std::sync::Arc<QTensor>,
    layers: Vec<Layer>,
    last: Norm,
    output: QMatMul,
    cos: Tensor,
    sin: Tensor,
    scales: Scales,
    heads: Heads,
    /// The text that `past` is about, and what comes after it
    known: Vec<u32>,
    after: Vec<f32>,
}

/// Numbers of GGUF files have many types.
fn number(value: &Value) -> Option<f64> {
    Some(match value {
        Value::U8(v) => f64::from(*v),
        Value::I8(v) => f64::from(*v),
        Value::U16(v) => f64::from(*v),
        Value::I16(v) => f64::from(*v),
        Value::U32(v) => f64::from(*v),
        Value::I32(v) => f64::from(*v),
        Value::U64(v) => *v as f64,
        Value::I64(v) => *v as f64,
        Value::F32(v) => f64::from(*v),
        Value::F64(v) => *v,
        // One for each layer, which are all the same here
        Value::Array(all) => all.first().and_then(number)?,
        _ => return None,
    })
}

/// Each byte is a character in the list of tokens, as not all of them can be seen. Returns which byte that is.
fn byte_of(c: char) -> Option<u8> {
    let is_itself = |b: u32| matches!(b, 0x21..=0x7e | 0xa1..=0xac | 0xae..=0xff);
    let code = u32::from(c);
    if code < 256 {
        return is_itself(code).then_some(code as u8);
    }
    // The others come after those, in their order.
    let others = (0..256u32).filter(|b| !is_itself(*b));
    { others }.nth(code as usize - 256).map(|b| b as u8)
}

/// Logarithms of how likely each is
fn likelihoods(logits: &[f32]) -> Vec<f32> {
    let most = logits.iter().copied().fold(f32::MIN, f32::max);
    let sum: f32 = logits.iter().map(|v| (v - most).exp()).sum();
    let all = sum.ln() + most;
    logits.iter().map(|v| v - all).collect()
}

impl Model {
    pub fn load(path: &Path) -> Result<Self> {
        let device = Device::Cpu;
        let mut file = File::open(path)?;
        let mut content = Content::read(&mut file)?;
        // That of Granite cuts text like that of Llama 3, but candle doesn't know it by this name.
        if let Some(Value::String(cuts)) = content.metadata.get_mut("tokenizer.ggml.pre")
            && cuts == "dbrx"
        {
            "llama3".clone_into(cuts);
        }
        let text = |key: &str| match content.metadata.get(key) {
            Some(Value::String(text)) => text.clone(),
            _ => String::new(),
        };
        let family = text("general.architecture");
        if !matches!(family.as_str(), "granite" | "llama") {
            bail!("it is a model of an unknown kind: {family:?}");
        }
        let find = |key: &str| {
            let value = content.metadata.get(&format!("{family}.{key}"));
            value.and_then(number)
        };
        let get = |key: &str| match find(key) {
            Some(value) => Ok(value),
            None => bail!("it doesn't say its {key}"),
        };
        let width = get("embedding_length")? as usize;
        let count = get("attention.head_count")? as usize;
        if count == 0 || !width.is_multiple_of(count) {
            bail!("it has {count} heads for {width} numbers");
        }
        let heads = Heads {
            count,
            of_keys: find("attention.head_count_kv").map_or(count, |v| v as usize),
            size: width / count,
        };
        if heads.of_keys == 0 || !count.is_multiple_of(heads.of_keys) {
            bail!("{count} heads can't share {} keys", heads.of_keys);
        }
        let scales = Scales {
            embedding: find("embedding_scale").unwrap_or(1.0),
            residual: find("residual_scale").unwrap_or(1.0),
            attention: { find("attention.scale") }
                .unwrap_or_else(|| 1.0 / (heads.size as f64).sqrt()),
            logits: find("logit_scale").unwrap_or(1.0),
        };
        let least = get("attention.layer_norm_rms_epsilon")?;
        let base = find("rope.freq_base").unwrap_or(10000.0);
        let (cos, sin) = turns(heads.size, base)?;

        let mut tensor = |name: &str| content.tensor(&mut file, name, &device);
        let mut layers = Vec::new();
        for i in 0..get("block_count")? as usize {
            let mut norm = |name: &str| -> Result<Norm> {
                let weight = tensor(&format!("blk.{i}.{name}.weight"))?;
                let weight = weight.dequantize(&device)?;
                Ok(Norm { weight, least })
            };
            let (before_attention, before_rest) = (norm("attn_norm")?, norm("ffn_norm")?);
            let mut weights =
                |name: &str| QMatMul::from_qtensor(tensor(&format!("blk.{i}.{name}.weight"))?);
            layers.push(Layer {
                before_attention,
                query: weights("attn_q")?,
                key: weights("attn_k")?,
                value: weights("attn_v")?,
                attended: weights("attn_output")?,
                before_rest,
                gate: weights("ffn_gate")?,
                up: weights("ffn_up")?,
                down: weights("ffn_down")?,
                past: None,
            });
        }
        let last = Norm {
            weight: tensor("output_norm.weight")?.dequantize(&device)?,
            least,
        };
        let embedding = std::sync::Arc::new(tensor("token_embd.weight")?);
        // Small models use the same numbers for what comes in and what goes out.
        let output = match content.tensor_infos.contains_key("output.weight") {
            true => QMatMul::from_qtensor(tensor("output.weight")?)?,
            false => QMatMul::from_arc(embedding.clone())?,
        };

        let Some(Value::Array(tokens)) = content.metadata.get("tokenizer.ggml.tokens") else {
            bail!("it has no list of tokens");
        };
        let piece = |value: &Value| match value {
            Value::String(text) => text.chars().filter_map(byte_of).collect(),
            _ => Vec::new(),
        };
        let pieces: Vec<Vec<u8>> = tokens.iter().map(piece).collect();
        let end = content.metadata.get("tokenizer.ggml.eos_token_id");
        Ok(Self {
            tokenizer: Tokenizer::from_gguf(&content)?,
            pieces,
            end: end.and_then(number).map(|v| v as u32),
            embedding,
            layers,
            last,
            output,
            cos,
            sin,
            scales,
            heads,
            known: Vec::new(),
            after: Vec::new(),
        })
    }

    pub fn tokens(&self, text: &str) -> Vec<u32> {
        let found = self.tokenizer.encode_fast(text, false);
        found.map_or_else(|_| Vec::new(), |found| found.get_ids().to_vec())
    }

    pub fn pieces(&self) -> &[Vec<u8>] {
        &self.pieces
    }

    /// The text ends here.
    pub fn is_end(&self, token: u32) -> bool {
        self.end == Some(token)
    }

    /// How likely each token is after a text, as logarithms. The text has to have at least one token.
    pub fn after(&mut self, text: &[u32]) -> Result<&[f32]> {
        let same = { self.known.iter().zip(text) }
            .take_while(|(a, b)| a == b)
            .count();
        if same == text.len() && same == self.known.len() && !self.after.is_empty() {
            return Ok(&self.after);
        }
        // The last one has to be computed, as it says what is next.
        let same = same.min(text.len().saturating_sub(1));
        self.known.truncate(same);
        self.after.clear();
        let places: Vec<usize> = (same..text.len()).collect();
        let rows = [places.len() - 1];
        let found = self.compute(&text[same..], &places, same, None, &rows, true)?;
        self.known = text.to_vec();
        self.after = found.into_iter().next().unwrap_or_default();
        Ok(&self.after)
    }

    /// How likely each of these is as a whole after a text, as logarithms. They don't know of each other.
    pub fn score(&mut self, text: &[u32], all: &[Vec<u32>]) -> Result<Vec<f32>> {
        let after = self.after(text)?;
        let first = |tokens: &Vec<u32>| match tokens.first() {
            Some(first) => after.get(*first as usize).copied().unwrap_or(f32::MIN),
            None => f32::MIN,
        };
        let mut scores: Vec<f32> = all.iter().map(first).collect();
        // All the rest at once: where each is, which one it belongs to, and what comes after it
        let (mut tokens, mut places, mut owners, mut next) = (vec![], vec![], vec![], vec![]);
        for (owner, word) in all.iter().enumerate() {
            for (i, pair) in word.windows(2).enumerate() {
                tokens.push(pair[0]);
                places.push(text.len() + i);
                owners.push(owner);
                next.push(pair[1]);
            }
        }
        if tokens.is_empty() {
            return Ok(scores);
        }
        let rows: Vec<usize> = (0..tokens.len()).collect();
        let found = self.compute(&tokens, &places, text.len(), Some(&owners), &rows, false)?;
        for ((row, owner), next) in found.iter().zip(owners).zip(next) {
            scores[owner] += row.get(next as usize).copied().unwrap_or(f32::MIN);
        }
        Ok(scores)
    }

    /// Compute what comes after some tokens, each of which sees the first `past` ones of what is known, and those before it
    /// in here with the same owner. Only `rows` are wanted.
    fn compute(
        &mut self,
        tokens: &[u32],
        places: &[usize],
        past: usize,
        owners: Option<&[usize]>,
        rows: &[usize],
        keeps: bool,
    ) -> Result<Vec<Vec<f32>>> {
        let (device, count) = (Device::Cpu, tokens.len());
        if places.iter().any(|p| *p >= MOST_TOKENS) {
            bail!("the text is too long");
        }
        let ids = Tensor::new(tokens, &device)?;
        let mut x = (self.embedding.embedding(&ids)?.unsqueeze(0)? * self.scales.embedding)?;
        let places: Vec<u32> = places.iter().map(|p| *p as u32).collect();
        let places = Tensor::new(places, &device)?;
        let cos = self.cos.index_select(&places, 0)?;
        let sin = self.sin.index_select(&places, 0)?;
        let mut hidden = Vec::with_capacity(count * (past + count));
        for i in 0..count {
            hidden.extend(std::iter::repeat_n(0f32, past));
            let sees = |j: usize| j <= i && owners.is_none_or(|all| all[i] == all[j]);
            hidden.extend((0..count).map(|j| if sees(j) { 0.0 } else { f32::NEG_INFINITY }));
        }
        let hidden = Tensor::from_vec(hidden, (1, 1, count, past + count), &device)?;
        let (heads, scales) = (&self.heads, &self.scales);
        let split = |x: Tensor, count_of: usize| {
            x.reshape((1, count, count_of, heads.size))?
                .transpose(1, 2)?
                .contiguous()
        };
        let share = |x: &Tensor| -> Result<Tensor> {
            let (times, (_, of, length, size)) = (heads.count / heads.of_keys, x.dims4()?);
            x.unsqueeze(2)?
                .expand((1, of, times, length, size))?
                .reshape((1, of * times, length, size))
        };
        for layer in &mut self.layers {
            let y = layer.before_attention.forward(&x)?;
            let query = rope_i(&split(layer.query.forward(&y)?, heads.count)?, &cos, &sin)?;
            let key = rope_i(&split(layer.key.forward(&y)?, heads.of_keys)?, &cos, &sin)?;
            let value = split(layer.value.forward(&y)?, heads.of_keys)?;
            let (key, value) = match layer.past.as_ref().filter(|_| past > 0) {
                Some((keys, values)) => (
                    Tensor::cat(&[&keys.narrow(2, 0, past)?, &key], 2)?,
                    Tensor::cat(&[&values.narrow(2, 0, past)?, &value], 2)?,
                ),
                None => (key, value),
            };
            let (keys, values) = (share(&key)?, share(&value)?);
            if keeps {
                layer.past = Some((key, value));
            }
            let fits = (query.matmul(&keys.t()?)? * scales.attention)?;
            let fits = softmax_last_dim(&fits.broadcast_add(&hidden)?)?;
            let y = fits.matmul(&values)?.transpose(1, 2)?;
            let y = y.reshape((1, count, heads.count * heads.size))?;
            x = (x + (layer.attended.forward(&y)? * scales.residual)?)?;
            let y = layer.before_rest.forward(&x)?;
            let y = (silu(&layer.gate.forward(&y)?)? * layer.up.forward(&y)?)?;
            x = (x + (layer.down.forward(&y)? * scales.residual)?)?;
        }
        let rows: Vec<u32> = rows.iter().map(|r| *r as u32).collect();
        let x = x
            .squeeze(0)?
            .index_select(&Tensor::new(rows, &device)?, 0)?;
        let logits = (self.output.forward(&self.last.forward(&x)?)? / scales.logits)?;
        let all = logits.to_vec2::<f32>()?;
        Ok(all.iter().map(|row| likelihoods(row)).collect())
    }
}

/// How far each pair of numbers is turned for each place in a text
fn turns(size: usize, base: f64) -> Result<(Tensor, Tensor)> {
    let speeds: Vec<f32> = (0..size)
        .step_by(2)
        .map(|i| (1.0 / base.powf(i as f64 / size as f64)) as f32)
        .collect();
    let speeds = Tensor::from_vec(speeds, (1, size / 2), &Device::Cpu)?;
    let places = Tensor::arange(0u32, MOST_TOKENS as u32, &Device::Cpu)?;
    let places = places.to_dtype(DType::F32)?.reshape((MOST_TOKENS, 1))?;
    let all = places.matmul(&speeds)?;
    Ok((all.cos()?, all.sin()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_of_tokens() {
        assert_eq!(byte_of('a'), Some(b'a'));
        // A space and a line break, as they are written there
        assert_eq!(byte_of('Ġ'), Some(b' '));
        assert_eq!(byte_of('Ċ'), Some(b'\n'));
        assert_eq!(byte_of('é'), Some(0xe9));
        assert_eq!(byte_of('中'), None);
        let all: Vec<u8> = (0..=0x143)
            .filter_map(char::from_u32)
            .filter_map(byte_of)
            .collect();
        assert_eq!(all.len(), 256);
    }

    #[test]
    fn all_together_are_one() {
        let all = likelihoods(&[1.0, 2.0, 3.0]);
        let sum: f32 = all.iter().map(|v| v.exp()).sum();
        assert!((sum - 1.0).abs() < 1e-5);
        assert!(all[2] > all[1]);
    }
}
