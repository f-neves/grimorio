//! O motor que roda as redes: o rten ou, na montagem com `--features tract`, o tract.

#[cfg(all(feature = "rten", feature = "tract"))]
compile_error!("escolha um motor: o tract pede `--no-default-features --features tract`");

#[cfg(feature = "rten")]
pub use with_rten::Lane;
#[cfg(feature = "rten")]
pub(crate) use with_rten::Net;
#[cfg(feature = "tract")]
pub use with_tract::Lane;
#[cfg(feature = "tract")]
pub(crate) use with_tract::Net;

/// O que saiu da rede, com a última dimensão.
pub(crate) struct Output {
    pub(crate) data: Vec<f32>,
    pub(crate) last: usize,
}

#[cfg(feature = "rten")]
mod with_rten {
    use std::sync::Arc;

    use rten::{Model, RunOptions, ThreadPool, Value};
    use rten_tensor::prelude::*;

    use super::Output;
    use crate::Fault;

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
        /// Este motor aceita qualquer tamanho: os esperados não lhe dizem nada.
        pub(crate) fn load(file: Vec<u8>, _sizes: &[[usize; 2]]) -> Result<Self, Fault> {
            Ok(Self(
                Model::load(file).map_err(|e| Fault::Load(e.to_string()))?,
            ))
        }

        pub(crate) fn plans(&self) -> usize {
            0
        }

        pub(crate) fn run(
            &self,
            [height, width]: [usize; 2],
            input: Vec<f32>,
            lane: &Lane,
        ) -> Result<Output, Fault> {
            let input =
                Value::from_shape([1, 3, height, width], input).map_err(|_| Fault::Shape)?;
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
}

#[cfg(feature = "tract")]
mod with_tract {
    use std::collections::HashMap;
    use std::io::Cursor;
    use std::sync::{Arc, Mutex, PoisonError};

    use tract_onnx::prelude::*;
    use tract_onnx::tract_core::model::TypedRunnableModel;

    use super::Output;
    use crate::Fault;

    /// O tract roda na thread de quem chama.
    #[derive(Debug, Clone)]
    pub struct Lane;

    impl Lane {
        pub fn new(_threads: usize) -> Self {
            Self
        }
    }

    type Plan = Arc<TypedRunnableModel>;

    /// Um plano por tamanho de entrada, montado antes ou na primeira vez que o tamanho aparece.
    pub(crate) struct Net {
        model: InferenceModel,
        plans: Mutex<HashMap<[usize; 2], Plan>>,
    }

    impl Net {
        pub(crate) fn load(file: Vec<u8>, sizes: &[[usize; 2]]) -> Result<Self, Fault> {
            // Sem o `value_info`: o tract lê errado as dimensões com fração do arquivo do
            // PaddleOCR (issue 2724), e o formato vem da entrada declarada no plano.
            let model = tract_onnx::onnx()
                .with_ignore_value_info(true)
                .model_for_read(&mut Cursor::new(file))
                .map_err(|e| Fault::Load(format!("{e:#}")))?;
            let net = Self {
                model,
                plans: Mutex::default(),
            };
            for &size in sizes {
                net.plan(size)?;
            }
            Ok(net)
        }

        pub(crate) fn plans(&self) -> usize {
            let plans = self.plans.lock();
            plans.unwrap_or_else(PoisonError::into_inner).len()
        }

        fn plan(&self, size: [usize; 2]) -> Result<Plan, Fault> {
            let plans = || self.plans.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(plan) = plans().get(&size) {
                return Ok(Arc::clone(plan));
            }
            // Fora da trava: a outra fila não espera por esta.
            let shape = [1, 3, size[0], size[1]];
            let plan = self
                .model
                .clone()
                .with_input_fact(0, f32::fact(shape).into())
                .and_then(|model| model.into_optimized())
                .and_then(|model| model.into_runnable())
                .map_err(|e| Fault::Load(format!("{e:#}")))?;
            Ok(Arc::clone(plans().entry(size).or_insert(plan)))
        }

        pub(crate) fn run(
            &self,
            size: [usize; 2],
            input: Vec<f32>,
            _lane: &Lane,
        ) -> Result<Output, Fault> {
            let input =
                Tensor::from_shape(&[1, 3, size[0], size[1]], &input).map_err(|_| Fault::Shape)?;
            let run = |e: TractError| Fault::Run(format!("{e:#}"));
            let out = self.plan(size)?.run(tvec!(input.into())).map_err(run)?;
            let out = out.first().ok_or(Fault::Shape)?;
            let view = out.to_plain_array_view::<f32>().map_err(run)?;
            Ok(Output {
                last: view.shape().last().copied().unwrap_or(0),
                data: view.iter().copied().collect(),
            })
        }
    }
}
