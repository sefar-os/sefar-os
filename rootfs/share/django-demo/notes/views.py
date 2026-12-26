import platform

import django

from django.http import JsonResponse
from django.shortcuts import redirect, render

from .models import Note


def index(request):
    return render(
        request,
        "notes/index.html",
        {
            "notes": Note.objects.order_by("id"),
            "django": django.get_version(),
            "system": platform.uname().version,
        },
    )


def add(request, text):
    Note.objects.create(text=text)
    return redirect("/")


def api(request):
    return JsonResponse({"notes": list(Note.objects.order_by("id").values_list("text", flat=True))})
