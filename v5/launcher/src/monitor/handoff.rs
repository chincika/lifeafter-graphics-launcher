//! Bounded evidence: one launched process, at most one official broker, one terminal.
//! Handles are retained by the production adapter. A missing link is never guessed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Id { pub pid:u32, pub raw:u64 } // 100-ns FILETIME, not elapsed seconds
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Role { Entry, Broker, Binary, Legacy, Unknown }
#[derive(Clone, Copy, Debug)]
pub struct Row { pub id:Id, pub parent:u32, pub role:Role, pub ready:bool }
pub trait Held { fn id(&self)->Id; fn alive_at(&self, born:u64)->bool; }
pub struct Chain<H> {
    entry:H, direct:Role, broker:Option<H>, staged:Option<Id>, ambiguous:bool,
}
impl<H:Held> Chain<H> {
    pub fn new(entry:H,direct:Role)->Self{ Self{entry,direct,broker:None,staged:None,ambiguous:false} }
    pub fn entry(&self)->Id { self.entry.id() }
    pub fn step(&mut self,rows:&[Row],mut pin:impl FnMut(&Row)->Option<H>)->Option<Id>{
        if self.ambiguous{return None;}
        let start=self.entry.id();
        if self.direct==Role::Entry {
            for row in rows.iter().filter(|r| r.role==Role::Broker && r.parent==start.pid && self.entry.alive_at(r.id.raw)){
                if let Some(b)=self.broker.as_ref(){
                    if b.id()!=row.id { self.ambiguous=true;return None; }
                } else if let Some(b)=pin(row){
                    if b.id()==row.id {self.broker=Some(b);}
                }
            }
        }
        // Unknown/foreign sibling on this particular chain is ambiguous: do not
        // silently discard it and choose a better-looking same-root process.
        if rows.iter().any(|r| r.role==Role::Unknown && (
            r.id==start || (r.parent==start.pid && (r.id.raw==0 || self.entry.alive_at(r.id.raw)))
            || self.broker.as_ref().is_some_and(|b|r.parent==b.id().pid && (r.id.raw==0 || b.alive_at(r.id.raw))))) {
            self.ambiguous=true;return None;
        }
        let mut found=None;
        for row in rows{
            let related=match self.direct{
                Role::Legacy | Role::Binary => row.role==self.direct && row.id==start,
                Role::Entry if row.role==Role::Binary => {
                    (row.parent==start.pid && self.entry.alive_at(row.id.raw))
                    || self.broker.as_ref().is_some_and(|b| row.parent==b.id().pid && b.alive_at(row.id.raw))
                },
                _ => false,
            };
            if !related {continue;}
            if found.is_some_and(|(id,_)|id!=row.id) || self.staged.is_some_and(|id|id!=row.id) {
                self.ambiguous=true;return None;
            }
            found=Some((row.id,row.ready));
        }
        let (id,ready)=found?;
        let prev=self.staged.replace(id);
        // Need a client window plus repeat observation of the same unique terminal.
        (ready && prev==Some(id)).then_some(id)
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    #[derive(Clone,Copy)]struct Span(Id,u64);
    impl Held for Span{fn id(&self)->Id{self.0} fn alive_at(&self,b:u64)->bool{b>=self.0.raw&&b<=self.1}}
    fn id(p:u32,b:u64)->Id{Id{pid:p,raw:b}}
    fn row(p:u32,b:u64,pp:u32,r:Role,ready:bool)->Row{Row{id:id(p,b),parent:pp,role:r,ready}}
    fn entry()->Chain<Span>{Chain::new(Span(id(33768,100),120),Role::Entry)}
    fn broker()->Row{row(31068,110,33768,Role::Broker,false)}
    fn client()->Row{row(3684,140,31068,Role::Binary,true)}
    fn pin(r:&Row)->Option<Span>{Some(Span(r.id,180))}
    #[test]fn real_three_hops_late_first_poll(){let mut c=entry();let a=[broker(),client()];assert_eq!(c.step(&a,pin),None);assert_eq!(c.step(&[client()],pin),Some(client().id));}
    #[test]fn real_three_hops_early_first_poll(){let mut c=entry();assert_eq!(c.step(&[row(33768,100,42,Role::Entry,true)],pin),None);assert_eq!(c.step(&[broker()],pin),None);assert_eq!(c.step(&[client()],pin),None);assert_eq!(c.step(&[client()],pin),Some(client().id));}
    #[test]fn transient_broker_never_seen_no_guess(){let mut c=entry();for _ in 0..5{assert_eq!(c.step(&[client()],pin),None);}}
    #[test]fn prior_broker_holds_ancestry_after_exit_only_for_overlapping_birth(){let mut c=entry();c.step(&[broker()],pin);let late=row(3684,181,31068,Role::Binary,true);for _ in 0..3{assert_eq!(c.step(&[late],pin),None);}}
    #[test]fn root_pid_reuse_by_new_parent(){let mut c=entry();let b=row(31068,150,33768,Role::Broker,false);for _ in 0..4{assert_eq!(c.step(&[b,client()],pin),None);}}
    #[test]fn reused_broker_object_and_wrong_pin_refused(){let mut c=entry();for _ in 0..4{assert_eq!(c.step(&[broker(),client()],|_|Some(Span(id(31068,999),1500))),None);}}
    #[test]fn conflicting_siblings_stay_unclaimed_even_if_one_exits(){let mut c=entry();let b=row(777,141,31068,Role::Binary,true);assert_eq!(c.step(&[broker(),client(),b],pin),None);for _ in 0..3{assert_eq!(c.step(&[client()],pin),None);}}
    #[test]fn two_same_root_brokers_remain_ambiguous(){let mut c=entry();let b=row(31100,114,33768,Role::Broker,false);for _ in 0..3{assert_eq!(c.step(&[broker(),b,client()],pin),None);}}
    #[test]fn foreign_or_unreadable_image_never_claims(){for mut a in [[broker(),client()],[broker(),client()]] .into_iter().enumerate(){let (i,ref mut rows)=a;rows[i].role=Role::Unknown;let mut c=entry();for _ in 0..3{assert_eq!(c.step(rows,pin),None);}}}
    #[test]fn unverified_sibling_is_not_silently_discarded(){let mut c=entry();let u=row(900,0,31068,Role::Unknown,false);assert_eq!(c.step(&[broker(),client(),u],pin),None);for _ in 0..3{assert_eq!(c.step(&[client()],pin),None);}}
    #[test]fn direct_flavors_and_pid_reuse(){for mode in [Role::Binary,Role::Legacy]{let s=id(123,300);let mut c=Chain::new(Span(s,999),mode);let r=row(123,300,88,mode,true);for i in [1,2]{let bad=row(123,300+i,88,mode,true);assert_eq!(c.step(&[bad],pin),None);}assert_eq!(c.step(&[r],pin),None);assert_eq!(c.step(&[r],pin),Some(s));}}
    #[test]fn multiple_launches_owned_separately(){let mut a=entry();let mut b=Chain::new(Span(id(1200,95),130),Role::Entry);let other=row(999,115,1200,Role::Binary,true);let r=[broker(),client(),other];a.step(&r,pin);b.step(&r,pin);assert_eq!(a.step(&r,pin),Some(client().id));assert_eq!(b.step(&r,pin),Some(other.id));}
    #[test]fn wait_for_window_and_do_not_promote_short_lived_entry(){let mut c=entry();let mut r=client();r.ready=false;for _ in 0..3{assert_eq!(c.step(&[broker(),r],pin),None);}assert_eq!(c.step(&[client()],pin),Some(client().id));}
}
