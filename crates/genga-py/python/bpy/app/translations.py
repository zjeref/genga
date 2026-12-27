"""bpy.app.translations: everything stays English."""

locale = "en_US"
locales = ("en_US",)


class contexts:
    default = "*"


def register(module, translations):
    pass


def unregister(module):
    pass


def pgettext(msgid, msgctxt=None):
    return msgid


pgettext_n = pgettext_iface = pgettext_tip = pgettext_rpt = pgettext_data = pgettext
