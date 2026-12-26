from django.contrib import admin
from django.urls import path

from notes import views

urlpatterns = [
    path("", views.index),
    path("add/<str:text>", views.add),
    path("api/notes", views.api),
    path("admin/", admin.site.urls),
]
