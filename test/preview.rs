use super::*;

#[test]
#[ignore = "requires an interactive Windows desktop with DWM"]
fn live_thumbnail_round_trip() -> Result<()> {
    use windows::Win32::UI::WindowsAndMessaging::*;
    struct Window(HWND);
    impl Drop for Window {
        fn drop(&mut self) {
            unsafe {
                let _ = DestroyWindow(self.0);
            }
        }
    }
    unsafe {
        let flags = WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        let back = Window(CreateWindowExW(flags | WS_EX_TOPMOST, w!("STATIC"), None, WS_POPUP | WS_VISIBLE | WINDOW_STYLE(4), 40, 40, 500, 400, None, None, None, None)?);
        use windows::Win32::Graphics::Gdi::*;
        UpdateWindow(back.0).ok()?;
        let source = Window(CreateWindowExW(flags | WS_EX_TOPMOST, w!("STATIC"), w!("Smooth"), WS_POPUP | WS_VISIBLE | WINDOW_STYLE(6), 40, 40, 400, 300, None, None, None, None)?);
        let target =
            Window(CreateWindowExW(flags | WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOPMOST | WS_EX_TRANSPARENT, w!("STATIC"), None, WS_POPUP | WS_VISIBLE, 40, 40, 500, 400, None, None, None, None)?);
        UpdateWindow(source.0).ok()?;
        let disabled = BOOL::from(true);
        DwmSetWindowAttribute(source.0, DWMWA_TRANSITIONS_FORCEDISABLED, &disabled as *const _ as _, size_of::<BOOL>() as u32)?;
        DwmFlush()?;
        DwmFlush()?;
        let mut thumbs = Thumbs::new(target.0 .0 as isize);
        let list = [(source.0 .0 as isize, rect(340., 220., 160., 120.))];
        // The probe lies beyond the source window, over the dark backdrop.
        let probes = || -> Result<(u32, u32)> {
            DwmFlush()?;
            DwmFlush()?;
            let dc = GetDC(None);
            let color = GetPixel(dc, 460, 320).0;
            // Three pixels below the final top edge, outside the initial scaled image.
            let edge = GetPixel(dc, 460, 263).0;
            let _ = ReleaseDC(None, dc);
            Ok((color, edge))
        };
        let pixel = || probes().map(|pair| pair.0);
        let background = pixel()?;
        assert_ne!(background, 0xffffff);
        let time = Duration::from_millis(400);
        let entrance = Some(((420., 400.), time));
        thumbs.present(&list, 9., entrance);
        if thumbs.origin.is_some() {
            let sample = |rising: bool| -> Result<()> {
                let mut frames = vec![];
                let mut scaled = false;
                let start = std::time::Instant::now();
                while start.elapsed() < time + Duration::from_millis(80) {
                    let (center, edge) = probes()?;
                    scaled |= center != background && edge == background;
                    frames.push(center & 255);
                }
                eprintln!("preview intensity {frames:?}");
                assert!(scaled, "expected the thumbnail edge to move");
                assert_eq!(probes()?.1, if rising { 0xffffff } else { background });
                assert!(frames.iter().any(|&v| v > (background & 255) && v < 255));
                assert!(frames.windows(2).all(|v| if rising { v[0] <= v[1] } else { v[0] >= v[1] }));
                Ok(())
            };
            sample(true)?;
            assert_eq!(pixel()?, 0xffffff);
            assert!(thumbs.dismiss(time));
            sample(false)?;
            assert_eq!(pixel()?, background);
            // Reopen before exit cleanup, even when the target is unchanged.
            thumbs.present(&list, 9., entrance);
            sample(true)?;
        }
        assert_eq!(pixel()?, 0xffffff);
        thumbs.clear();
        assert_eq!(pixel()?, background);
        let _ = ShowWindow(source.0, SW_SHOWMINNOACTIVE);
        assert!(IsIconic(source.0).as_bool());
        thumbs.show(&list, 9.);
        assert_eq!(pixel()?, 0xffffff);
        thumbs.recover();
        assert_eq!(pixel()?, background);
        thumbs.show(&list, 9.);
        assert_eq!(pixel()?, 0xffffff);
    }
    Ok(())
}
