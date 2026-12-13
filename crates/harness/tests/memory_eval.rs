//! Offline CI evaluation. Fixtures use deterministic 384-d vectors, not an external encoder.
#[path = "memory_eval/corpus.rs"]
mod corpus;
use chrono::NaiveDate;
use corpus::*;
use rusqlite::params;
use studypal_harness::{
    embedding::{normalize, Vector, DIM},
    modules::memory::{
        fts,
        retrieval::{midnight, search, Query},
        vectors::{blob, Flat},
        MIGRATIONS,
    },
    store::{Store, CORE_MIGRATIONS},
};

fn vector(topic: usize, slot: usize) -> Vector {
    let mut v = [0.; DIM];
    v[topic] = 1.;
    v[32 + slot] = 0.65;
    normalize(&mut v).unwrap();
    v
}
#[test]
fn multiweek_recall_mrr_and_unrelated_rate() {
    let tmp = tempfile::tempdir().unwrap();
    let store = Store::open_with(
        tmp.path().join("lessons.db"),
        &[CORE_MIGRATIONS, MIGRATIONS].concat(),
    )
    .unwrap();
    let now = midnight(NaiveDate::from_ymd_opt(2026, 12, 11).unwrap()).unwrap();
    store.write_blocking(move|tx|{
        let mut index=Flat::default();
        for (topic,(_,_,examples)) in LESSONS.iter().enumerate(){
            for (slot,text) in examples.iter().enumerate(){
                let id=format!("lesson-{topic}-{slot}");
                let v=vector(topic,slot);
                let at=now-(slot as i64*7+1)*86_400_000;
                tx.execute("INSERT INTO memory_items(id,text,type,scope,sources,valid_from,created_at,updated_at,embedding,embed_model)
                    VALUES(?1,?2,'note',?3,'[1]',?4,?4,?4,?5,'fixed')",params![id,text,format!("project:{}",topic%3),at,blob(&v)])?;
                fts::index(tx,"item",&id,text)?;
                index.upsert(id,Some(v));
            }
        }
        let (mut recall,mut rr,mut unrelated,mut returned,mut n)=(0.,0.,0,0,0);
        for (topic,(regular,yesterday,_)) in LESSONS.iter().enumerate(){
            for (text,slots) in [(*regular,vec![0,1,2,3,4]),(*yesterday,vec![0])]{
                let expected:Vec<_>=slots.iter().map(|s|format!("lesson-{topic}-{s}")).collect();
                let q=vector(topic,8);
                let hits=search(tx,&index,&Query{text,now,vector:Some(&q),project:&(topic%3).to_string(),limit:5,budget:1024,..Default::default()})?;
                let relevant=hits.iter().filter(|h|expected.contains(&h.id)).count();
                recall+=relevant as f64/expected.len() as f64;
                if let Some(position)=hits.iter().position(|h|expected.contains(&h.id)){rr+=1./(position+1) as f64;}
                unrelated+=hits.len()-relevant;
                returned+=hits.len();n+=1;
                println!("query={text} related={relevant}/{} top={:?}",expected.len(),hits.iter().map(|h|&h.id).collect::<Vec<_>>());
            }
        }
        recall/=n as f64;
        println!("queries={n} Recall@5={recall:.4} MRR={:.4} unrelated={unrelated}/{returned} ({:.4})",rr/n as f64,unrelated as f64/returned.max(1) as f64);
        assert!(recall>=0.85);
        Ok(())
    }).unwrap();
}
