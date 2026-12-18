//! Just enough of the ONNX protobuf schema to read a static inference graph:
//! nodes, attributes, initializers, graph inputs/outputs and metadata.
//! <https://github.com/onnx/onnx/blob/main/onnx/onnx.proto>

use std::collections::HashMap;

pub struct Model {
    pub graph: Graph,
    pub metadata: HashMap<String, String>,
}

#[derive(Default)]
pub struct Graph {
    pub nodes: Vec<Node>,
    pub initializers: Vec<Tensor>,
    pub inputs: Vec<ValueInfo>,
    pub outputs: Vec<String>,
}

#[derive(Default)]
pub struct ValueInfo {
    pub name: String,
    pub shape: Vec<i64>,
}

#[derive(Default)]
pub struct Node {
    pub op: String,
    pub inputs: Vec<String>,
    pub outputs: Vec<String>,
    pub attributes: Vec<Attribute>,
}

#[derive(Default)]
pub struct Attribute {
    pub name: String,
    pub f: f32,
    pub i: i64,
    pub s: Vec<u8>,
    pub t: Option<Tensor>,
    pub floats: Vec<f32>,
    pub ints: Vec<i64>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Data {
    F32(Vec<f32>),
    I64(Vec<i64>),
}

#[derive(Default)]
pub struct Tensor {
    pub name: String,
    pub dims: Vec<i64>,
    data_type: i32,
    raw: Vec<u8>,
    floats: Vec<f32>,
    ints: Vec<i64>,
    int32s: Vec<i64>,
}

const FLOAT: i32 = 1;
const INT32: i32 = 6;
const INT64: i32 = 7;

impl Tensor {
    pub fn data(&self) -> Result<Data, String> {
        let count = self.dims.iter().try_fold(1usize, |n, &d| {
            usize::try_from(d).ok().and_then(|d| n.checked_mul(d))
        });
        let count = count.ok_or_else(|| format!("tensor {} has invalid dims", self.name))?;
        let data = match self.data_type {
            FLOAT if !self.raw.is_empty() => Data::F32(
                self.raw
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|b| f32::from_le_bytes(*b))
                    .collect(),
            ),
            FLOAT => Data::F32(self.floats.clone()),
            INT64 if !self.raw.is_empty() => Data::I64(
                self.raw
                    .as_chunks::<8>()
                    .0
                    .iter()
                    .map(|b| i64::from_le_bytes(*b))
                    .collect(),
            ),
            INT64 => Data::I64(self.ints.clone()),
            INT32 if !self.raw.is_empty() => Data::I64(
                self.raw
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|b| i64::from(i32::from_le_bytes(*b)))
                    .collect(),
            ),
            INT32 => Data::I64(self.int32s.clone()),
            other => return Err(format!("tensor {} has unsupported type {other}", self.name)),
        };
        let len = match &data {
            Data::F32(v) => v.len(),
            Data::I64(v) => v.len(),
        };
        if len != count {
            return Err(format!(
                "tensor {} holds {len} values, not {count}",
                self.name
            ));
        }
        Ok(data)
    }
}

pub fn parse(bytes: &[u8]) -> Result<Model, String> {
    let mut graph = None;
    let mut metadata = HashMap::new();
    for field in Fields(bytes) {
        match field? {
            (7, Value::Bytes(b)) => graph = Some(parse_graph(b)?),
            (14, Value::Bytes(b)) => {
                let (mut key, mut value) = (String::new(), String::new());
                for field in Fields(b) {
                    match field? {
                        (1, Value::Bytes(b)) => key = string(b)?,
                        (2, Value::Bytes(b)) => value = string(b)?,
                        _ => {}
                    }
                }
                metadata.insert(key, value);
            }
            _ => {}
        }
    }
    Ok(Model {
        graph: graph.ok_or("model has no graph")?,
        metadata,
    })
}

fn parse_graph(bytes: &[u8]) -> Result<Graph, String> {
    let mut graph = Graph::default();
    for field in Fields(bytes) {
        match field? {
            (1, Value::Bytes(b)) => graph.nodes.push(parse_node(b)?),
            (5, Value::Bytes(b)) => graph.initializers.push(parse_tensor(b)?),
            (11, Value::Bytes(b)) => graph.inputs.push(parse_value_info(b)?),
            (12, Value::Bytes(b)) => graph.outputs.push(parse_value_info(b)?.name),
            _ => {}
        }
    }
    Ok(graph)
}

fn parse_node(bytes: &[u8]) -> Result<Node, String> {
    let mut node = Node::default();
    for field in Fields(bytes) {
        match field? {
            (1, Value::Bytes(b)) => node.inputs.push(string(b)?),
            (2, Value::Bytes(b)) => node.outputs.push(string(b)?),
            (4, Value::Bytes(b)) => node.op = string(b)?,
            (5, Value::Bytes(b)) => node.attributes.push(parse_attribute(b)?),
            (7, Value::Bytes(b)) if !b.is_empty() && b != b"ai.onnx" => {
                return Err(format!("unsupported operator domain {}", string(b)?));
            }
            _ => {}
        }
    }
    Ok(node)
}

fn parse_attribute(bytes: &[u8]) -> Result<Attribute, String> {
    let mut attribute = Attribute::default();
    for field in Fields(bytes) {
        match field? {
            (1, Value::Bytes(b)) => attribute.name = string(b)?,
            (2, Value::Fixed32(v)) => attribute.f = f32::from_bits(v),
            (3, Value::Varint(v)) => attribute.i = v as i64,
            (4, Value::Bytes(b)) => attribute.s = b.to_vec(),
            (5, Value::Bytes(b)) => attribute.t = Some(parse_tensor(b)?),
            (7, value) => floats(value, &mut attribute.floats)?,
            (8, value) => varints(value, &mut attribute.ints)?,
            _ => {}
        }
    }
    Ok(attribute)
}

fn parse_tensor(bytes: &[u8]) -> Result<Tensor, String> {
    let mut tensor = Tensor::default();
    for field in Fields(bytes) {
        match field? {
            (1, value) => varints(value, &mut tensor.dims)?,
            (2, Value::Varint(v)) => tensor.data_type = v as i32,
            (4, value) => floats(value, &mut tensor.floats)?,
            (5, value) => varints(value, &mut tensor.int32s)?,
            (7, value) => varints(value, &mut tensor.ints)?,
            (8, Value::Bytes(b)) => tensor.name = string(b)?,
            (9, Value::Bytes(b)) => tensor.raw = b.to_vec(),
            (13, _) => return Err("external tensor data is not supported".into()),
            _ => {}
        }
    }
    Ok(tensor)
}

fn parse_value_info(bytes: &[u8]) -> Result<ValueInfo, String> {
    let mut info = ValueInfo::default();
    for field in Fields(bytes) {
        match field? {
            (1, Value::Bytes(b)) => info.name = string(b)?,
            // TypeProto.tensor_type.shape.dim[].dim_value
            (2, Value::Bytes(b)) => {
                for field in Fields(b) {
                    let (1, Value::Bytes(tensor)) = field? else {
                        continue;
                    };
                    for field in Fields(tensor) {
                        let (2, Value::Bytes(shape)) = field? else {
                            continue;
                        };
                        for field in Fields(shape) {
                            let (1, Value::Bytes(dim)) = field? else {
                                continue;
                            };
                            let mut value = -1;
                            for field in Fields(dim) {
                                if let (1, Value::Varint(v)) = field? {
                                    value = v as i64;
                                }
                            }
                            info.shape.push(value);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    Ok(info)
}

fn string(bytes: &[u8]) -> Result<String, String> {
    String::from_utf8(bytes.to_vec()).map_err(|_| "invalid UTF-8 in model".to_string())
}

fn floats(value: Value, out: &mut Vec<f32>) -> Result<(), String> {
    match value {
        Value::Fixed32(v) => out.push(f32::from_bits(v)),
        Value::Bytes(b) if b.len() % 4 == 0 => {
            out.extend(b.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)))
        }
        _ => return Err("malformed float list".into()),
    }
    Ok(())
}

fn varints(value: Value, out: &mut Vec<i64>) -> Result<(), String> {
    match value {
        Value::Varint(v) => out.push(v as i64),
        Value::Bytes(mut b) => {
            while !b.is_empty() {
                out.push(varint(&mut b)? as i64);
            }
        }
        _ => return Err("malformed integer list".into()),
    }
    Ok(())
}

enum Value<'a> {
    Varint(u64),
    Fixed64,
    Bytes(&'a [u8]),
    Fixed32(u32),
}

fn varint(bytes: &mut &[u8]) -> Result<u64, String> {
    let mut value = 0u64;
    for shift in (0..64).step_by(7) {
        let (&byte, rest) = bytes.split_first().ok_or("truncated model")?;
        *bytes = rest;
        value |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Ok(value);
        }
    }
    Err("malformed varint in model".into())
}

/// Iterates the (field number, value) pairs of one protobuf message.
struct Fields<'a>(&'a [u8]);

impl<'a> Iterator for Fields<'a> {
    type Item = Result<(u64, Value<'a>), String>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.0.is_empty() {
            return None;
        }
        let mut read = || -> Result<(u64, Value<'a>), String> {
            let key = varint(&mut self.0)?;
            let value = match key & 7 {
                0 => Value::Varint(varint(&mut self.0)?),
                1 => {
                    self.0 = self.0.get(8..).ok_or("truncated model")?;
                    Value::Fixed64
                }
                2 => {
                    let len = usize::try_from(varint(&mut self.0)?).map_err(|e| e.to_string())?;
                    if len > self.0.len() {
                        return Err("truncated model".into());
                    }
                    let (bytes, rest) = self.0.split_at(len);
                    self.0 = rest;
                    Value::Bytes(bytes)
                }
                5 => {
                    let bytes = self.0.get(..4).ok_or("truncated model")?;
                    self.0 = &self.0[4..];
                    Value::Fixed32(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
                }
                wire => return Err(format!("unsupported protobuf wire type {wire}")),
            };
            Ok((key >> 3, value))
        };
        let result = read();
        if result.is_err() {
            self.0 = &[];
        }
        Some(result)
    }
}
