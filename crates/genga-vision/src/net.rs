//! A network on the processor.

use crate::models;
use genga_core::{Error, Result};
use rten::ValueOrView;
use rten_tensor::{NdTensor, Tensor, prelude::*};
use std::sync::{Arc, Mutex};

pub(crate) struct Net {
    model: rten::Model,
    name: &'static str,
}
impl Net {
    /// Loaded networks stay in memory while somebody holds them.
    pub fn load(key: &'static str) -> Result<Arc<Net>> {
        static LOADED: Mutex<Vec<(&str, std::sync::Weak<Net>)>> = Mutex::new(vec![]);
        if let Some(n) = LOADED.lock().unwrap().iter().find(|n| n.0 == key).and_then(|n| n.1.upgrade()) {
            return Ok(n);
        }
        models::need(&[key])?;
        let m = models::model(key);
        let path = m.path();
        let model = rten::Model::load_file(&path).map_err(|e| Error::other(format!("{} is damaged ({e}); delete it and run vision.setup again", path.display())))?;
        let n = Arc::new(Net { model, name: m.name });
        let mut l = LOADED.lock().unwrap();
        l.retain(|n| n.0 != key);
        l.push((key, Arc::downgrade(&n)));
        Ok(n)
    }
    /// Run on one picture: `data` is channels x height x width.
    pub fn run(&self, data: Vec<f32>, [h, w]: [usize; 2]) -> Result<Vec<Tensor<f32>>> {
        let bad = |e: String| Error::other(format!("{}: {e}", self.name));
        let x = NdTensor::from_data([1, 3, h, w], data);
        let ids = self.model.output_ids().to_vec();
        let out = self.model.run(vec![(self.model.input_ids()[0], ValueOrView::from(x.view()))], &ids, None).map_err(|e| bad(e.to_string()))?;
        // labels are whole numbers; nobody here needs them
        Ok(out.into_iter().filter_map(|v| v.try_into().ok()).collect())
    }
}
