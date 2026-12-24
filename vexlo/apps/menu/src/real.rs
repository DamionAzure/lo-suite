//! The real libraries behind the menu.
use crate::{Backend, Child, Tool};
use countant_vexlo::{Countant, model::Source, varled};
use std::rc::Rc;
use wakebouy_vexlo::{Wakebouy, ads, model::Feed};

pub struct Real {
    varled: Option<Rc<varled::VarLedLib>>,
    ads: Option<Rc<ads::Ads>>,
    key: Option<String>,
    capacity: u64,
}

impl Real {
    /// `key` is for keyed VarLed regions, `capacity` the ADS observer ring (0 = the library's default).
    pub fn new(key: Option<String>, capacity: u64) -> Real {
        Real { varled: None, ads: None, key, capacity }
    }
}

impl Backend for Real {
    fn library(&mut self, tool: Tool) -> Result<String, String> {
        let path = match tool {
            Tool::Countant => {
                if self.varled.is_none() {
                    self.varled = Some(varled::VarLedLib::load()?);
                }
                self.varled.as_ref().map(|l| l.path.clone())
            }
            Tool::Wakebouy => {
                if self.ads.is_none() {
                    self.ads = Some(ads::Ads::load()?);
                }
                self.ads.as_ref().map(|l| l.path.clone())
            }
        };
        Ok(path.unwrap_or_default().display().to_string())
    }

    fn regions(&mut self, tool: Tool) -> Vec<String> {
        match tool {
            Tool::Countant => varled::discover_regions(),
            Tool::Wakebouy => ads::discover_regions().iter().map(i64::to_string).collect(),
        }
    }

    fn open(&mut self, tool: Tool, region: Option<&str>) -> Box<dyn Child> {
        match tool {
            Tool::Countant => {
                let lib = self.varled.clone().expect("the menu opens a tool only after its library loaded");
                let key = self.key.clone();
                let connect = Box::new(move |name: &str| -> Box<dyn Source> { Box::new(varled::RegionSource::new(lib.clone(), name, key.clone())) });
                Box::new(Countant::new(region.map(String::from), connect, Box::new(varled::discover_regions)))
            }
            Tool::Wakebouy => {
                let lib = self.ads.clone().expect("the menu opens a tool only after its library loaded");
                let capacity = self.capacity;
                let connect = Box::new(move |id: i64| -> Box<dyn Feed> { Box::new(ads::AdsFeed::new(lib.clone(), id, capacity)) });
                Box::new(Wakebouy::new(region.and_then(|r| r.parse().ok()), connect, Box::new(ads::discover_regions)))
            }
        }
    }
}
