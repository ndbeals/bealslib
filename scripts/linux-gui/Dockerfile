# A desktop without a screen for the examples of beals-gui and beals-widgets. See run.sh.
FROM debian:trixie-slim
RUN apt-get update \
    && apt-get install -y --no-install-recommends \
        sway grim wtype tesseract-ocr fonts-dejavu-core hicolor-icon-theme \
        mesa-vulkan-drivers libvulkan1 libfontconfig1 libxkbcommon0 libxkbcommon-x11-0 libxcb1 libx11-xcb1 \
        python3 python3-pywayland python3-cffi-backend libwayland-dev pkgconf \
    && rm -rf /var/lib/apt/lists/*
# Python for the pointer that sway lets a program move.
COPY wlr-virtual-pointer-unstable-v1.xml /
RUN mkdir /proto && python3 -m pywayland.scanner -o /proto -i /usr/share/wayland/wayland.xml \
        /wlr-virtual-pointer-unstable-v1.xml \
    && touch /proto/__init__.py
ENV LANG=C.UTF-8 HOME=/tmp XDG_RUNTIME_DIR=/tmp/run WLR_BACKENDS=headless WLR_RENDERER=pixman PYTHONDONTWRITEBYTECODE=1 OMP_THREAD_LIMIT=1
CMD ["sh", "/gui/start.sh"]
