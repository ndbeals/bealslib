# A headless KWin for tests/wayland.rs: no screen, GPU or input devices. See run.sh.
FROM debian:trixie-slim
# The binary may raise its priority, which a container doesn't allow: without setcap -r it won't start.
RUN apt-get update \
    && apt-get install -y --no-install-recommends kwin-wayland foot fonts-dejavu-core hicolor-icon-theme dbus-bin dbus-daemon libcap2-bin \
    && setcap -r /usr/bin/kwin_wayland \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --create-home tester
COPY each-test.sh /each-test.sh
# Before 6.8, KWin shows its window list only to programs whose .desktop file asks for it.
# KDE finds that file through the menu.
COPY tests.desktop /usr/share/applications/tests.desktop
COPY applications.menu /etc/xdg/menus/applications.menu
USER tester
ENV LANG=C.UTF-8 BEALS_WAYLAND_TESTS=kwin
CMD ["dbus-run-session", "sh", "/each-test.sh"]
