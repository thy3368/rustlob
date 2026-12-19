use std::collections::HashMap;

pub(crate) fn named_params<const N: usize>(entries: [(&str, mysql::Value); N]) -> mysql::Params {
    mysql::Params::Named(
        entries
            .into_iter()
            .map(|(name, value)| (name.as_bytes().to_vec(), value))
            .collect::<HashMap<_, _>>(),
    )
}
