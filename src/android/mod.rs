use std::path::PathBuf;

#[cfg(target_os = "android")]
mod imp {
    use std::path::PathBuf;
    use std::sync::{Mutex, OnceLock};

    use jni::objects::{GlobalRef, JClass, JObject, JString, JValue};
    use jni::sys::jint;
    use jni::{JNIEnv, JavaVM};

    static SERVICE_CLASS: OnceLock<Mutex<Option<GlobalRef>>> = OnceLock::new();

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

    fn sdk_int(env: &mut JNIEnv<'_>) -> jni::errors::Result<i32> {
        env.get_static_field("android/os/Build$VERSION", "SDK_INT", "I")?
            .i()
    }

    fn audio_permission_name(env: &mut JNIEnv<'_>) -> jni::errors::Result<&'static str> {
        if sdk_int(env)? >= 33 {
            Ok("android.permission.READ_MEDIA_AUDIO")
        } else {
            Ok("android.permission.READ_EXTERNAL_STORAGE")
        }
    }

    fn load_service_class(env: &mut JNIEnv<'_>, activity: &JObject<'_>) -> Option<GlobalRef> {
        let cell = SERVICE_CLASS.get_or_init(|| Mutex::new(None));
        if let Ok(guard) = cell.lock() {
            if let Some(ref cls) = *guard {
                return Some(cls.clone());
            }
        }

        let loader = env
            .call_method(activity, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])
            .ok()?
            .l()
            .ok()?;
        if loader.is_null() {
            return None;
        }
        let class_name = env.new_string("dev.itszain.picoplay.PicoMediaService").ok()?;
        let cls_obj = env
            .call_method(
                &loader,
                "loadClass",
                "(Ljava/lang/String;)Ljava/lang/Class;",
                &[JValue::Object(&class_name)],
            )
            .ok()?
            .l()
            .ok()?;
        if cls_obj.is_null() {
            return None;
        }
        let global = env.new_global_ref(&cls_obj).ok()?;
        if let Ok(mut guard) = cell.lock() {
            *guard = Some(global.clone());
        }
        Some(global)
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

    pub fn request_permissions() {
        let _ = with_env(|env, activity| {
            let api = sdk_int(env)?;
            let perm = audio_permission_name(env)?;
            let str_cls = env.find_class("java/lang/String")?;
            let jperm = env.new_string(perm)?;

            if api >= 33 {
                let arr = env.new_object_array(2, &str_cls, &jperm)?;
                let jnotif = env.new_string("android.permission.POST_NOTIFICATIONS")?;
                env.set_object_array_element(&arr, 1, &jnotif)?;
                env.call_method(
                    activity,
                    "requestPermissions",
                    "([Ljava/lang/String;I)V",
                    &[JValue::Object(&arr), JValue::Int(1001)],
                )?;
            } else {
                let arr = env.new_object_array(1, &str_cls, &jperm)?;
                env.call_method(
                    activity,
                    "requestPermissions",
                    "([Ljava/lang/String;I)V",
                    &[JValue::Object(&arr), JValue::Int(1001)],
                )?;
            }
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

    pub fn system_bar_insets_px() -> (f32, f32) {
        with_env(|env, activity| {
            let res = env
                .call_method(
                    activity,
                    "getResources",
                    "()Landroid/content/res/Resources;",
                    &[],
                )?
                .l()?;
            if res.is_null() {
                return Ok((0.0, 0.0));
            }
            let top = dimen_px(env, &res, "status_bar_height").unwrap_or(0.0);
            let bottom = dimen_px(env, &res, "navigation_bar_height").unwrap_or(0.0);
            Ok((top, bottom))
        })
        .unwrap_or((0.0, 0.0))
    }

    fn dimen_px(env: &mut JNIEnv<'_>, res: &JObject<'_>, name: &str) -> jni::errors::Result<f32> {
        let jname = env.new_string(name)?;
        let jtype = env.new_string("dimen")?;
        let jpkg = env.new_string("android")?;
        let id = env
            .call_method(
                res,
                "getIdentifier",
                "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)I",
                &[
                    JValue::Object(&jname),
                    JValue::Object(&jtype),
                    JValue::Object(&jpkg),
                ],
            )?
            .i()?;
        if id <= 0 {
            return Ok(0.0);
        }
        let px = env
            .call_method(res, "getDimensionPixelSize", "(I)I", &[JValue::Int(id)])?
            .i()?;
        Ok(px.max(0) as f32)
    }

    pub fn sync_media_notification(
        title: &str,
        subtitle: &str,
        is_playing: bool,
        duration_ms: i64,
        position_ms: i64,
    ) {
        let _ = with_env(|env, activity| {
            let Some(cls_ref) = load_service_class(env, activity) else {
                return Ok(());
            };
            let cls: &JClass<'_> = cls_ref.as_obj().into();
            let jtitle = env.new_string(title)?;
            let jsub = env.new_string(subtitle)?;
            env.call_static_method(
                cls,
                "syncPlayback",
                "(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;ZJJ)V",
                &[
                    JValue::Object(activity),
                    JValue::Object(&jtitle),
                    JValue::Object(&jsub),
                    JValue::Bool(u8::from(is_playing)),
                    JValue::Long(duration_ms),
                    JValue::Long(position_ms),
                ],
            )?;
            Ok(())
        });
    }

    pub fn stop_media_service() {
        let _ = with_env(|env, activity| {
            let Some(cls_ref) = load_service_class(env, activity) else {
                return Ok(());
            };
            let cls: &JClass<'_> = cls_ref.as_obj().into();
            env.call_static_method(
                cls,
                "stopService",
                "(Landroid/content/Context;)V",
                &[JValue::Object(activity)],
            )?;
            Ok(())
        });
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_itszain_picoplay_PicoMediaService_nativeOnMediaAction(
        _env: JNIEnv<'_>,
        _cls: JClass<'_>,
        action: jint,
    ) {
        if let Some(engine) = crate::audio::global_engine() {
            match action {
                1 => engine.set_playing(true),
                2 => engine.set_playing(false),
                3 => engine.toggle_playing(),
                4 => engine.play_next(true),
                5 => engine.play_prev(),
                6 => engine.stop(),
                _ => {}
            }
        }
    }
}

#[cfg(not(target_os = "android"))]
mod imp {
    use std::path::PathBuf;

    pub fn has_audio_permission() -> bool {
        true
    }

    pub fn request_permissions() {}

    pub fn external_storage_dir() -> Option<PathBuf> {
        None
    }

    pub fn system_bar_insets_px() -> (f32, f32) {
        (0.0, 0.0)
    }

    pub fn sync_media_notification(
        _title: &str,
        _subtitle: &str,
        _is_playing: bool,
        _duration_ms: i64,
        _position_ms: i64,
    ) {
    }

    pub fn stop_media_service() {}
}

pub fn has_audio_permission() -> bool {
    imp::has_audio_permission()
}

pub fn request_permissions() {
    imp::request_permissions();
}

pub fn external_storage_dir() -> Option<PathBuf> {
    imp::external_storage_dir()
}

pub fn system_bar_insets_px() -> (f32, f32) {
    imp::system_bar_insets_px()
}

pub fn sync_media_notification(
    title: &str,
    subtitle: &str,
    is_playing: bool,
    duration_ms: i64,
    position_ms: i64,
) {
    imp::sync_media_notification(title, subtitle, is_playing, duration_ms, position_ms);
}

pub fn stop_media_service() {
    imp::stop_media_service();
}
