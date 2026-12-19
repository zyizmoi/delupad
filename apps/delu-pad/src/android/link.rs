//! What the connection is like over JNI, for the download that starts by itself
//! (src/delu_sync/link.rs): `ConnectivityManager.getActiveNetwork` and
//! `isActiveNetworkMetered`. Needs `ACCESS_NETWORK_STATE`. Anything that cannot be read is
//! `Unknown`.

use gpui_platform_android::{android_app, with_activity};
use jni::{jni_sig, jni_str, objects::JValue};

use crate::delu_sync::link::Link;

/// The connection as it is now.
pub(crate) fn current() -> Link {
    let Some(app) = android_app() else {
        return Link::Unknown;
    };
    let read = with_activity(&app, |env, activity| {
        use anyhow::Context as _;
        let name = env
            .new_string("connectivity")
            .context("alloc service name")?;
        let manager = env
            .call_method(
                activity,
                jni_str!("getSystemService"),
                jni_sig!((name: "java.lang.String") -> "java.lang.Object"),
                &[JValue::Object(&name)],
            )
            .context("getSystemService")?
            .l()
            .context("service is not an object")?;
        anyhow::ensure!(!manager.is_null(), "service missing");
        let network = env
            .call_method(
                &manager,
                jni_str!("getActiveNetwork"),
                jni_sig!(() -> "android.net.Network"),
                &[],
            )
            .context("getActiveNetwork")?
            .l()
            .context("network is not an object")?;
        if network.is_null() {
            return Ok(Link::Offline);
        }
        let metered = env
            .call_method(
                &manager,
                jni_str!("isActiveNetworkMetered"),
                jni_sig!(() -> bool),
                &[],
            )
            .context("isActiveNetworkMetered")?
            .z()
            .context("not a boolean")?;
        Ok(if metered { Link::Metered } else { Link::Open })
    });
    read.unwrap_or_else(|e| {
        log::warn!("android: connection state: {e:#}");
        Link::Unknown
    })
}
