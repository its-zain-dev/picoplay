use std::path::PathBuf;

#[cfg(target_os = "android")]
mod imp {
    use std::path::PathBuf;
    use std::sync::{Mutex, OnceLock};

    use jni::objects::{GlobalRef, JObject, JString, JValue};
    use jni::{JNIEnv, JavaVM};

    static WAKE_LOCK: OnceLock<Mutex<Option<GlobalRef>>> = OnceLock::new();

    fn with_env<F, R>(f: F) -> Option<R>
    where
        F: FnOnce(&mut JNIEnv<'_>, &JObject<'_>) -> jni::errors::Result<R>,
    {
        let ctx = ndk_context::android_context();
        if ctx.vm().is_null() || ctx.context().is_null() {
            return None;
        }
        let vm = unsafe { JavaVM::from_raw(ctx.vm().cast()) }.ok()?;
        let mut env = vm.attach_current_thread().ok()?;
        // Borrowed reference to the NativeActivity; wrap in a local ref so dropping it never frees the global activity.
        let raw_obj = unsafe { JObject::from_raw(ctx.context().cast()) };
        let local_activity = env.new_local_ref(&raw_obj).ok()?;
        std::mem::forget(raw_obj);

        let res = f(&mut env, &local_activity);
        if env.exception_check().unwrap_or(false) {
            let _ = env.exception_clear();
            return None;
        }
        res.ok()
    }

    fn audio_permission_name(env: &mut JNIEnv<'_>) -> jni::errors::Result<&'static str> {
        let sdk_int = env
            .get_static_field("android/os/Build$VERSION", "SDK_INT", "I")?
            .i()?;
        if sdk_int >= 33 {
            Ok("android.permission.READ_MEDIA_AUDIO")
        } else {
            Ok("android.permission.READ_EXTERNAL_STORAGE")
        }
    }

    pub fn has_audio_permission() -> bool {
        with_env(|env, activity| {
            let perm = audio_permission_name(env)?;
            let jperm = env.new_string(perm)?;
            let status = env
                .call_method(
                    activity,
                    "checkSelfPermission",
                    "(Ljava/lang/String;)I",
                    &[JValue::Object(&jperm)],
                )?
                .i()?;
            Ok(status == 0)
        })
        .unwrap_or(false)
    }

    pub fn request_audio_permission() {
        let _ = with_env(|env, activity| {
            let perm = audio_permission_name(env)?;
            let str_cls = env.find_class("java/lang/String")?;
            let jperm = env.new_string(perm)?;
            let arr = env.new_object_array(1, str_cls, jperm)?;
            env.call_method(
                activity,
                "requestPermissions",
                "([Ljava/lang/String;I)V",
                &[JValue::Object(&arr), JValue::Int(1001)],
            )?;
            Ok(())
        });
    }

    pub fn external_storage_dir() -> Option<PathBuf> {
        with_env(|env, _activity| {
            let file_obj = env
                .call_static_method(
                    "android/os/Environment",
                    "getExternalStorageDirectory",
                    "()Ljava/io/File;",
                    &[],
                )?
                .l()?;
            if file_obj.is_null() {
                return Ok(None);
            }
            let path_obj = env
                .call_method(&file_obj, "getAbsolutePath", "()Ljava/lang/String;", &[])?
                .l()?;
            if path_obj.is_null() {
                return Ok(None);
            }
            let jstr = JString::from(path_obj);
            let rust_str: String = env.get_string(&jstr)?.into();
            Ok(Some(PathBuf::from(rust_str)))
        })
        .flatten()
    }

    pub fn set_wake_lock(acquire: bool) {
        let lock_cell = WAKE_LOCK.get_or_init(|| Mutex::new(None));
        let Ok(mut guard) = lock_cell.lock() else {
            return;
        };

        let _ = with_env(|env, activity| {
            if guard.is_none() {
                if !acquire {
                    return Ok(());
                }
                let service_name = env.new_string("power")?;
                let pm = env
                    .call_method(
                        activity,
                        "getSystemService",
                        "(Ljava/lang/String;)Ljava/lang/Object;",
                        &[JValue::Object(&service_name)],
                    )?
                    .l()?;
                if pm.is_null() {
                    return Ok(());
                }
                let tag = env.new_string("picoplay:audio")?;
                // PowerManager.PARTIAL_WAKE_LOCK == 1
                let wl = env
                    .call_method(
                        &pm,
                        "newWakeLock",
                        "(ILjava/lang/String;)Landroid/os/PowerManager$WakeLock;",
                        &[JValue::Int(1), JValue::Object(&tag)],
                    )?
                    .l()?;
                if wl.is_null() {
                    return Ok(());
                }
                env.call_method(&wl, "setReferenceCounted", "(Z)V", &[JValue::Bool(0)])?;
                let global = env.new_global_ref(&wl)?;
                *guard = Some(global);
            }

            if let Some(ref wl_ref) = *guard {
                let held = env
                    .call_method(wl_ref.as_obj(), "isHeld", "()Z", &[])?
                    .z()?;
                if acquire && !held {
                    env.call_method(wl_ref.as_obj(), "acquire", "()V", &[])?;
                } else if !acquire && held {
                    env.call_method(wl_ref.as_obj(), "release", "()V", &[])?;
                }
            }
            Ok(())
        });
    }
}

#[cfg(not(target_os = "android"))]
mod imp {
    use std::path::PathBuf;

    pub fn has_audio_permission() -> bool {
        true
    }

    pub fn request_audio_permission() {}

    pub fn external_storage_dir() -> Option<PathBuf> {
        None
    }

    pub fn set_wake_lock(_acquire: bool) {}
}

pub fn has_audio_permission() -> bool {
    imp::has_audio_permission()
}

pub fn request_audio_permission() {
    imp::request_audio_permission();
}

pub fn external_storage_dir() -> Option<PathBuf> {
    imp::external_storage_dir()
}

pub fn set_wake_lock(acquire: bool) {
    imp::set_wake_lock(acquire);
}
