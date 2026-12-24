//! O motor que roda as redes: o rten ou, na montagem com `--features tract`, o tract.

use std::error::Error;

#[cfg(feature = "tract")]
pub use with_tract::Engine;

#[cfg(not(feature = "tract"))]
pub use with_rten::Engine;

#[cfg(not(feature = "tract"))]
mod with_rten {
    use super::Error;
    use rten::{Model, Value};

    pub struct Engine(Model);

    impl Engine {
        pub fn load(path: &str, _shape: [usize; 4]) -> Result<Self, Box<dyn Error>> {
            Ok(Self(Model::load_file(path)?))
        }

        pub fn run(&self, shape: [usize; 4], pixels: Vec<f32>) -> Result<Value, Box<dyn Error>> {
            Ok(self
                .0
                .run_one(Value::from_shape(shape, pixels)?.into(), None)?)
        }

        /// Os números que saíram, em ordem.
        pub fn read(output: Value) -> Result<Vec<f32>, Box<dyn Error>> {
            Ok(output
                .into_tensor::<f32>()
                .ok_or("saída estranha")?
                .into_data())
        }
    }
}

#[cfg(feature = "tract")]
mod with_tract {
    use super::Error;
    use std::sync::Arc;
    use tract_onnx::prelude::*;
    use tract_onnx::tract_core::model::TypedRunnableModel;

    pub struct Engine(Arc<TypedRunnableModel>);

    impl Engine {
        pub fn load(path: &str, shape: [usize; 4]) -> Result<Self, Box<dyn Error>> {
            // Sem o `value_info`: o tract lê errado as dimensões com fração do arquivo do
            // PaddleOCR (issue 2724), e o formato vem da entrada declarada aqui.
            let model = tract_onnx::onnx()
                .with_ignore_value_info(true)
                .model_for_path(path)?
                .with_input_fact(0, f32::fact(shape).into())?
                .into_optimized()?
                .into_runnable()?;
            Ok(Self(model))
        }

        pub fn run(
            &self,
            shape: [usize; 4],
            pixels: Vec<f32>,
        ) -> Result<TVec<TValue>, Box<dyn Error>> {
            Ok(self
                .0
                .run(tvec!(Tensor::from_shape(&shape, &pixels)?.into()))?)
        }

        /// Os números que saíram, em ordem.
        pub fn read(output: TVec<TValue>) -> Result<Vec<f32>, Box<dyn Error>> {
            Ok(output[0]
                .to_plain_array_view::<f32>()?
                .iter()
                .copied()
                .collect())
        }
    }
}
