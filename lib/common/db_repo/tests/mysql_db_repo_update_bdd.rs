//! MySQL 仓储的更新测试只需要 ID 和价格。
use db_repo::adapter::mysql_db_repo::MySqlDbRepo;
use db_repo::core::db_repo::CmdRepo;
use diff::{ChangeLog, ChangeType, Entity, EntityError, FieldChange, FromCreatedEvent};

#[derive(Debug, Clone, PartialEq)]
struct TestEntity {
    id: u64,
    price: u64,
}

impl Entity for TestEntity {
    type Id = u64;
    fn entity_id(&self) -> u64 {
        self.id
    }
    fn entity_type() -> &'static str {
        "TestEntity"
    }
    fn diff(&self, other: &Self) -> Vec<FieldChange> {
        if self.price == other.price {
            return Vec::default();
        }
        vec![FieldChange::new(
            "price",
            self.price.to_string(),
            other.price.to_string(),
        )]
    }
    fn replay(&mut self, event: &ChangeLog) -> Result<(), EntityError> {
        let ChangeType::Updated { changed_fields } = event.change_type() else {
            return Err(EntityError::Custom("expected update".into()));
        };
        for field in changed_fields {
            if field.field_name == "price" {
                self.price = parse_number(&field.new_value)?;
            }
        }
        Ok(())
    }
}

fn parse_number(value: &str) -> Result<u64, EntityError> {
    value
        .parse()
        .map_err(|e: std::num::ParseIntError| EntityError::DeserializationError(e.to_string()))
}

impl FromCreatedEvent for TestEntity {
    fn from_created_event(event: &ChangeLog) -> Result<Self, EntityError> {
        let fields = diff::extract_fields_from_created_event(event)?;
        let price = fields
            .get("price")
            .ok_or_else(|| EntityError::Custom("missing price".into()))?;
        Ok(Self {
            id: parse_number(event.entity_id())?,
            price: parse_number(price)?,
        })
    }
}

#[test]
fn scenario_update_single_field_after_creation() -> Result<(), Box<dyn std::error::Error>> {
    let mut entity = TestEntity {
        id: 1,
        price: 50000,
    };
    let mut restored = entity.clone();
    let repo: MySqlDbRepo<TestEntity> = MySqlDbRepo::new_mock();
    let updated = entity.track_update(|e| e.price = 51000)?;
    assert_eq!(updated.entity_id(), "1");
    restored.replay(&updated)?;
    assert_eq!(restored, entity);
    // mock 仓储中尚无该记录。
    assert!(repo.replay_event(&updated).is_err());
    Ok(())
}
