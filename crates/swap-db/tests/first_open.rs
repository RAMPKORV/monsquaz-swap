//! A first launch opens the new database from many host commands at once.

use std::sync::{Arc, Barrier};

use swap_db::{Db, migrations::LATEST_VERSION, migrations::schema_version};

// TODO(first-launch) map after Gherkin approval: The first start opens a new database without an error
#[test]
fn concurrent_first_opens_of_a_new_database_all_succeed() {
    for _ in 0..20 {
        let dir = tempfile::tempdir().unwrap();
        let path = Arc::new(dir.path().join("monsquaz.db"));
        let barrier = Arc::new(Barrier::new(8));
        let handles: Vec<_> = (0..8)
            .map(|_| {
                let path = Arc::clone(&path);
                let barrier = Arc::clone(&barrier);
                std::thread::spawn(move || {
                    barrier.wait();
                    Db::open(path.as_path())
                        .map(|_| ())
                        .map_err(|e| e.to_string())
                })
            })
            .collect();
        for handle in handles {
            handle.join().unwrap().expect("first open must succeed");
        }
        let db = Db::open(path.as_path()).unwrap();
        assert_eq!(schema_version(db.conn()).unwrap(), LATEST_VERSION);
    }
}
