//! O motor que roda as redes: o rten.

use std::sync::Arc;

use rten::{Model, RunOptions, ThreadPool, Value};
use rten_tensor::prelude::*;

use crate::Fault;

/// O que saiu da rede, com a última dimensão.
pub(crate) struct Output {
    pub(crate) data: Vec<f32>,
    pub(crate) last: usize,
}

/// Uma fila de trabalho das redes. Nome e rodapé andam cada um na sua.
#[derive(Debug, Clone)]
pub struct Lane(Arc<ThreadPool>);

impl Lane {
    pub fn new(threads: usize) -> Self {
        Self(Arc::new(ThreadPool::with_num_threads(threads)))
    }
}

pub(crate) struct Net(Model);

impl Net {
    pub(crate) fn load(file: Vec<u8>) -> Result<Self, Fault> {
        Ok(Self(
            Model::load(file).map_err(|e| Fault::Load(e.to_string()))?,
        ))
    }

    pub(crate) fn run(
        &self,
        [height, width]: [usize; 2],
        input: Vec<f32>,
        lane: &Lane,
    ) -> Result<Output, Fault> {
        let input = Value::from_shape([1, 3, height, width], input).map_err(|_| Fault::Shape)?;
        let options = RunOptions::default().with_thread_pool(Some(Arc::clone(&lane.0)));
        let out = self
            .0
            .run_one(input.into(), Some(options))
            .map_err(|e| Fault::Run(e.to_string()))?
            .into_tensor::<f32>()
            .ok_or(Fault::Shape)?;
        Ok(Output {
            last: out.shape().last().copied().unwrap_or(0),
            data: out.into_data(),
        })
    }
}
