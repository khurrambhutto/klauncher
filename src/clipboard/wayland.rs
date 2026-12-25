//! Both data-control protocols have the same selection event sequence.
use super::{
    Sink,
    capture::{choose, limit},
};
use anyhow::{Result, bail};
use std::{
    io::Read,
    os::{fd::AsFd, unix::net::UnixStream},
    time::Duration,
};
use wayland_client::{
    Connection, Dispatch, QueueHandle, delegate_noop,
    globals::{GlobalListContents, registry_queue_init},
    protocol::{wl_registry, wl_seat::WlSeat},
};
use wayland_protocols::ext::data_control::v1::client::{
    ext_data_control_device_v1 as ext_device, ext_data_control_manager_v1::ExtDataControlManagerV1,
    ext_data_control_offer_v1 as ext_offer,
};
use wayland_protocols_wlr::data_control::v1::client::{
    zwlr_data_control_device_v1 as wlr_device,
    zwlr_data_control_manager_v1::ZwlrDataControlManagerV1,
    zwlr_data_control_offer_v1 as wlr_offer,
};

struct Monitor {
    sink: Sink,
    finished: bool,
    initial: bool,
}
impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Monitor {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
delegate_noop!(Monitor:ignore WlSeat);
delegate_noop!(Monitor:ignore ExtDataControlManagerV1);
delegate_noop!(Monitor:ignore ZwlrDataControlManagerV1);

type Types = std::sync::Mutex<Vec<String>>;
macro_rules! protocol {
    ($device:ident,$dev:ident,$offer:ident,$item:ident)=>{
        impl Dispatch<$offer::$item,Types> for Monitor{
            fn event(_: &mut Self,_:&$offer::$item,event:$offer::Event,types:&Types,_:&Connection,_:&QueueHandle<Self>){
                if let $offer::Event::Offer{mime_type}=event{types.lock().unwrap().push(mime_type)}
            }
        }
        impl Dispatch<$device::$dev,()> for Monitor{
            wayland_client::event_created_child!(Monitor,$device::$dev,[
                $device::EVT_DATA_OFFER_OPCODE=>($offer::$item,Types::default())
            ]);
            fn event(state:&mut Self,_:&$device::$dev,event:$device::Event,_:&(),conn:&Connection,_:&QueueHandle<Self>){
                use wayland_client::Proxy;
                match event{
                    $device::Event::Selection{id}=>{
                        let skip=std::mem::replace(&mut state.initial,false);
                        if let Some(offer)=id{
                            if !skip && state.sink.active()
                                && let Some(types)=offer.data::<Types>()
                                && let Some(mime)=choose(&types.lock().unwrap())
                                && let Ok((read,write))=UnixStream::pair(){
                                    offer.receive(mime.to_owned(),write.as_fd());
                                    drop(write);
                                    if conn.flush().is_ok() && read.set_read_timeout(Some(Duration::from_secs(2))).is_ok(){
                                        let mut bytes=Vec::new();
                                        if read.take(limit(mime) as u64+1).read_to_end(&mut bytes).is_ok() && bytes.len()<=limit(mime){
                                            state.sink.capture(&mime.to_ascii_lowercase(),bytes,None);
                                        }
                                    }
                                }
                            offer.destroy();
                        }
                    }
                    $device::Event::PrimarySelection{id:Some(offer)}=>offer.destroy(),
                    $device::Event::Finished=>state.finished=true,
                    _=>{}
                }
            }
        }
    }
}
protocol!(
    ext_device,
    ExtDataControlDeviceV1,
    ext_offer,
    ExtDataControlOfferV1
);
protocol!(
    wlr_device,
    ZwlrDataControlDeviceV1,
    wlr_offer,
    ZwlrDataControlOfferV1
);
pub(super) fn run(sink: &Sink) -> Result<()> {
    let conn = Connection::connect_to_env()?;
    let (globals, mut queue) = registry_queue_init::<Monitor>(&conn)?;
    let qh = queue.handle();
    let seat = globals.bind::<WlSeat, _, _>(&qh, 1..=1, ())?;
    if let Ok(manager) = globals.bind::<ExtDataControlManagerV1, _, _>(&qh, 1..=1, ()) {
        manager.get_data_device(&seat, &qh, ());
    } else {
        globals
            .bind::<ZwlrDataControlManagerV1, _, _>(&qh, 1..=2, ())?
            .get_data_device(&seat, &qh, ());
    }
    sink.status("Wayland");
    let mut monitor = Monitor {
        sink: sink.clone(),
        finished: false,
        initial: true,
    };
    while !monitor.finished {
        queue.blocking_dispatch(&mut monitor)?;
    }
    bail!("Data control ended")
}
